//! Une garde pré-effet, composée à la frontière des outils de l'hôte.
//!
//! Ce décorateur ne remplace ni les déclarations ni les grants du harnais : il ajoute
//! un contrôle avant l'appel de la boîte intérieure, sans changer l'appel ou son
//! origine. Une origine absente reste absente ; une origine présente reste opaque.
//!
//! Pour contrôler les effets d'une recette, placer [`GuardedToolbox`] **sous** son
//! wrapper, autour de la boîte qui exécute ses sous-appels. Envelopper uniquement la
//! recette extérieure ne contrôle pas séparément ses étapes. Les moteurs de famille A
//! qui exécutent leurs outils pendant `Transport::stream` ne passent pas par cette
//! boîte : ce module ne leur apporte aucune garantie pré-effet.

use std::cell::RefCell;
use std::future::{Future, poll_fn};
use std::rc::Rc;
use std::task::Poll;

use async_trait::async_trait;
use this_agent::cite::SeenLedger;
use this_agent::evidence::Declaration;
use this_agent::substrate::Grants;

use crate::event::Outcome;
use crate::ports::{Cancel, ToolCallContext, Toolbox, forward_call};
use crate::wire::{ToolCall, ToolSpec};

/// Le contrôle pré-effet fourni explicitement par l'hôte.
///
/// `Ok(())` laisse passer ; tout `Err(motif)`, y compris une erreur de contrôle,
/// refuse sans appeler l'outil intérieur. Ce port ne crée aucun droit, ne modifie
/// aucun argument et n'atteste pas la vérité d'une origine fournie par l'hôte.
/// `None` est un appel sans contexte de livraison, notamment un sous-appel synthétique.
///
/// Le contrôle doit être sans effet métier et pouvoir être abandonné : son attente
/// est lâchée à l'annulation. Le décorateur ne fournit aucun minuteur. Sous un
/// [`crate::Harness`], la borne de `run_tool` englobe garde et outil, selon l'horloge
/// réellement injectée ; un appel direct peut attendre sans borne jusqu'à annulation.
/// Une boucle synchrone ne peut être interrompue ; une panique n'est pas transformée
/// en autorisation, ni isolée en `panic = "abort"`.
#[async_trait(?Send)]
pub trait ToolGuard {
    async fn check(
        &self,
        call: &ToolCall,
        cancel: &Cancel,
        context: Option<&ToolCallContext<'_>>,
    ) -> Result<(), String>;
}

/// Une [`Toolbox`] dont chaque appel doit franchir la même garde.
///
/// Les métadonnées sont relues sur la boîte intérieure à chaque demande ; son
/// registre de lectures reste le même `Rc`. La garde n'est pas appliquée à ces
/// lectures de métadonnées, seulement aux trois points d'entrée d'exécution.
pub struct GuardedToolbox {
    inner: Rc<dyn Toolbox>,
    guard: Rc<dyn ToolGuard>,
}

impl GuardedToolbox {
    pub fn new(inner: Rc<dyn Toolbox>, guard: Rc<dyn ToolGuard>) -> Self {
        Self { inner, guard }
    }

    async fn dispatch(
        &self,
        call: &ToolCall,
        cancel: &Cancel,
        context: Option<&ToolCallContext<'_>>,
    ) -> Outcome {
        if cancel.is_cancelled() {
            return cancelled();
        }

        let decision = {
            let mut check = self.guard.check(call, cancel, context);
            let mut cancellation = std::pin::pin!(cancel.cancelled());
            poll_fn(|cx| {
                // Enregistrer le réveil AVANT de sonder la garde : même une garde
                // suspendue qui ne regarde pas cancel doit pouvoir être abandonnée.
                if cancellation.as_mut().poll(cx).is_ready() {
                    return Poll::Ready(None);
                }
                let decision = check.as_mut().poll(cx);
                // La garde peut avoir posé cancel pendant son propre poll, y
                // compris en rendant Ok immédiatement : aucun effet ne doit suivre.
                if cancel.is_cancelled() {
                    return Poll::Ready(None);
                }
                decision.map(Some)
            })
            .await
        };

        // La future de garde est maintenant lâchée. Son Drop peut aussi avoir
        // annulé : relire le drapeau à la dernière frontière avant l'outil.
        if cancel.is_cancelled() {
            return cancelled();
        }
        match decision {
            Some(Ok(())) => forward_call(&*self.inner, call, cancel, context).await,
            Some(Err(reason)) => Outcome::refused(
                format!("appel refusé par la garde pré-effet : {reason}"),
                reason,
            ),
            None => cancelled(),
        }
    }
}

fn cancelled() -> Outcome {
    Outcome::failed(
        "appel annulé avant l'exécution de l'outil",
        "annulé avant effet",
    )
}

#[async_trait(?Send)]
impl Toolbox for GuardedToolbox {
    fn specs(&self) -> Vec<ToolSpec> {
        self.inner.specs()
    }

    fn declarations(&self) -> Vec<Declaration> {
        self.inner.declarations()
    }

    fn grants(&self) -> Option<Grants> {
        self.inner.grants()
    }

    fn vus(&self) -> Option<Rc<RefCell<SeenLedger>>> {
        self.inner.vus()
    }

    async fn call(&self, call: &ToolCall) -> Outcome {
        self.dispatch(call, &Cancel::new(), None).await
    }

    async fn call_with_cancel(&self, call: &ToolCall, cancel: &Cancel) -> Outcome {
        self.dispatch(call, cancel, None).await
    }

    async fn call_with_context(
        &self,
        call: &ToolCall,
        cancel: &Cancel,
        context: &ToolCallContext<'_>,
    ) -> Outcome {
        self.dispatch(call, cancel, Some(context)).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::task::{Context, Wake, Waker};

    use futures::executor::block_on;
    use serde_json::json;
    use this_agent::substrate::Grant;

    use crate::ports::DeliveryOrigin;

    type ContextSeen = Option<(usize, Option<usize>)>;

    fn context_seen(context: Option<&ToolCallContext<'_>>) -> ContextSeen {
        context.map(|c| {
            (
                c.index,
                c.origin.map(|o| o as *const DeliveryOrigin as usize),
            )
        })
    }

    fn call() -> ToolCall {
        ToolCall {
            id: "appel-1".into(),
            name: "ecrire".into(),
            arguments: json!({"texte": "inchangé"}),
        }
    }

    fn result() -> Outcome {
        Outcome::ok("écrit")
            .observed("avant", "après")
            .reading("lu")
    }

    #[derive(Default)]
    struct Inner {
        calls: RefCell<Vec<ToolCall>>,
        contexts: RefCell<Vec<ContextSeen>>,
        active: Cell<bool>,
        grants: RefCell<Option<Grants>>,
        seen: Rc<RefCell<SeenLedger>>,
    }

    impl Inner {
        fn record(&self, call: &ToolCall, context: Option<&ToolCallContext<'_>>) -> Outcome {
            self.calls.borrow_mut().push(call.clone());
            self.contexts.borrow_mut().push(context_seen(context));
            result()
        }
    }

    #[async_trait(?Send)]
    impl Toolbox for Inner {
        fn specs(&self) -> Vec<ToolSpec> {
            if self.active.get() {
                vec![ToolSpec {
                    name: "ecrire".into(),
                    description: "écrit".into(),
                    parameters: json!({"type": "object"}),
                }]
            } else {
                vec![]
            }
        }
        fn declarations(&self) -> Vec<Declaration> {
            if self.active.get() {
                vec![Declaration::writes("ecrire")]
            } else {
                vec![]
            }
        }
        fn grants(&self) -> Option<Grants> {
            self.grants.borrow().clone()
        }
        fn vus(&self) -> Option<Rc<RefCell<SeenLedger>>> {
            Some(self.seen.clone())
        }
        async fn call(&self, call: &ToolCall) -> Outcome {
            self.record(call, None)
        }
        async fn call_with_context(
            &self,
            call: &ToolCall,
            _: &Cancel,
            context: &ToolCallContext<'_>,
        ) -> Outcome {
            self.record(call, Some(context))
        }
    }

    struct Guard {
        answer: Result<(), String>,
        cancel: bool,
        contexts: RefCell<Vec<ContextSeen>>,
    }

    impl Guard {
        fn new(answer: Result<(), String>, cancel: bool) -> Rc<Self> {
            Rc::new(Self {
                answer,
                cancel,
                contexts: RefCell::new(vec![]),
            })
        }
    }

    #[async_trait(?Send)]
    impl ToolGuard for Guard {
        async fn check(
            &self,
            _: &ToolCall,
            cancel: &Cancel,
            context: Option<&ToolCallContext<'_>>,
        ) -> Result<(), String> {
            self.contexts.borrow_mut().push(context_seen(context));
            if self.cancel {
                cancel.cancel();
            }
            self.answer.clone()
        }
    }

    #[test]
    fn les_trois_entrees_passent_une_fois_et_conservent_appel_contexte_et_resultat() {
        let inner = Rc::new(Inner::default());
        let guard = Guard::new(Ok(()), false);
        let tb = GuardedToolbox::new(inner.clone(), guard.clone());
        let call = call();
        let cancel = Cancel::new();
        let origin = DeliveryOrigin::new("livraison");
        let context = ToolCallContext {
            index: 7,
            origin: Some(&origin),
        };
        assert_eq!(block_on(tb.call(&call)), result());
        assert_eq!(block_on(tb.call_with_cancel(&call, &cancel)), result());
        assert_eq!(
            block_on(tb.call_with_context(&call, &cancel, &context)),
            result()
        );
        assert_eq!(
            *inner.calls.borrow(),
            vec![call.clone(), call.clone(), call]
        );
        let expected = vec![None, None, context_seen(Some(&context))];
        assert_eq!(*guard.contexts.borrow(), expected);
        assert_eq!(*inner.contexts.borrow(), expected);
    }

    #[test]
    fn une_erreur_de_garde_refuse_les_trois_entrees_sans_effet() {
        let inner = Rc::new(Inner::default());
        let guard = Guard::new(Err("origine non vérifiable".into()), false);
        let tb = GuardedToolbox::new(inner.clone(), guard.clone());
        let call = call();
        let cancel = Cancel::new();
        let context = ToolCallContext {
            index: 0,
            origin: None,
        };
        for out in [
            block_on(tb.call(&call)),
            block_on(tb.call_with_cancel(&call, &cancel)),
            block_on(tb.call_with_context(&call, &cancel, &context)),
        ] {
            assert_eq!(out.refused.as_deref(), Some("origine non vérifiable"));
            assert!(out.failed.is_none() && out.before.is_empty() && out.after.is_empty());
        }
        assert_eq!(guard.contexts.borrow().len(), 3);
        assert!(inner.calls.borrow().is_empty());
    }

    #[test]
    fn annulation_avant_garde_et_apres_son_accord_ne_declenche_aucun_effet() {
        for before in [true, false] {
            let inner = Rc::new(Inner::default());
            let guard = Guard::new(Ok(()), !before);
            let tb = GuardedToolbox::new(inner.clone(), guard.clone());
            let cancel = Cancel::new();
            if before {
                cancel.cancel();
            }
            let out = block_on(tb.call_with_cancel(&call(), &cancel));
            assert!(out.failed.is_some() && out.refused.is_none());
            assert_eq!(guard.contexts.borrow().len(), usize::from(!before));
            assert!(inner.calls.borrow().is_empty());
        }
    }

    #[test]
    fn les_metadonnees_sont_dynamiques_et_le_registre_est_le_meme_rc() {
        let inner = Rc::new(Inner::default());
        let guard = Guard::new(Ok(()), false);
        let tb = GuardedToolbox::new(inner.clone(), guard.clone());
        assert!(tb.specs().is_empty() && tb.declarations().is_empty());
        assert!(tb.grants().is_none());
        inner.active.set(true);
        let mut grants = Grants::new();
        grants.put(Grant::refused("ecrire", "humain", "retiré"));
        *inner.grants.borrow_mut() = Some(grants.clone());
        assert_eq!(tb.specs(), inner.specs());
        assert_eq!(tb.declarations(), inner.declarations());
        assert_eq!(tb.grants(), Some(grants));
        assert!(Rc::ptr_eq(&tb.vus().unwrap(), &inner.seen));
        assert!(guard.contexts.borrow().is_empty());
    }

    struct OnDrop(Rc<Cell<bool>>);
    impl Drop for OnDrop {
        fn drop(&mut self) {
            self.0.set(true);
        }
    }

    struct Suspended(Rc<Cell<bool>>);
    #[async_trait(?Send)]
    impl ToolGuard for Suspended {
        async fn check(
            &self,
            _: &ToolCall,
            _: &Cancel,
            _: Option<&ToolCallContext<'_>>,
        ) -> Result<(), String> {
            let _drop = OnDrop(self.0.clone());
            std::future::pending().await
        }
    }

    #[derive(Default)]
    struct Wakes(AtomicUsize);
    impl Wake for Wakes {
        fn wake(self: Arc<Self>) {
            self.0.fetch_add(1, Ordering::SeqCst);
        }
    }

    #[test]
    fn une_garde_suspendue_est_reveillee_et_abandonnee_a_l_annulation() {
        let inner = Rc::new(Inner::default());
        let dropped = Rc::new(Cell::new(false));
        let tb = GuardedToolbox::new(inner.clone(), Rc::new(Suspended(dropped.clone())));
        let cancel = Cancel::new();
        let call = call();
        let mut future = std::pin::pin!(tb.call_with_cancel(&call, &cancel));
        let wakes = Arc::new(Wakes::default());
        let waker = Waker::from(wakes.clone());
        let mut cx = Context::from_waker(&waker);
        assert!(future.as_mut().poll(&mut cx).is_pending());
        cancel.cancel();
        assert_eq!(wakes.0.load(Ordering::SeqCst), 1);
        let Poll::Ready(out) = future.as_mut().poll(&mut cx) else {
            panic!("annulation ignorée")
        };
        assert!(out.failed.is_some() && out.refused.is_none());
        assert!(dropped.get());
        assert!(inner.calls.borrow().is_empty());
    }
}
