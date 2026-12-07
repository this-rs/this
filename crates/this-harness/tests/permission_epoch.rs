//! Durée de validité d'une question de consentement (HARNESS-V5).
//!
//! Une réponse à une ancienne question ne doit pas accorder un autre contexte :
//! changement de périmètre, reprise acceptée, ou révocation plus récente.
//! API publique seulement, vrais `Harness::send`, effets comptés dans l'outil.
//! Ces contre-épreuves précèdent la correction ; leur présence n'est pas une
//! démonstration d'exécution ou de vulnérabilité d'un produit déployé.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use async_trait::async_trait;
use futures::executor::block_on;
use serde_json::json;

use this_agent::substrate::{Grant, Grants};
use this_harness::{
    Cancel, Declaration, Delta, Event, Failure, Finish, Harness, Limits, Message, Outcome,
    Perimetre, Reply, Request, Snapshot, ToolCall, ToolSpec, Toolbox, Transport,
};

#[cfg(target_arch = "wasm32")]
wasm_bindgen_test::wasm_bindgen_test_configure!(run_in_browser);

const TOOL: &str = "write_state";

struct Asking(Cell<u32>);

#[async_trait(?Send)]
impl Transport for Asking {
    async fn stream(&self, request: &Request, _: &Cancel, _: Delta) -> Result<Reply, Failure> {
        if matches!(request.thread().last(), Some(Message::Tool { .. })) {
            return Ok(Reply {
                text: "fini".into(),
                finish: Finish::Stop,
                ..Reply::default()
            });
        }
        let n = self.0.get() + 1;
        self.0.set(n);
        Ok(Reply {
            calls: vec![ToolCall {
                id: format!("call-{n}"),
                name: TOOL.into(),
                arguments: json!({}),
            }],
            finish: Finish::Tools,
            ..Reply::default()
        })
    }
}

/// Aucun registre `vus` : la sûreté d'une question n'est pas conditionnée à la mémoire.
struct EffectBox(Rc<Cell<u32>>);

#[async_trait(?Send)]
impl Toolbox for EffectBox {
    fn specs(&self) -> Vec<ToolSpec> {
        vec![ToolSpec {
            name: TOOL.into(),
            description: "host write with counted effect".into(),
            parameters: json!({"type":"object"}),
        }]
    }

    fn declarations(&self) -> Vec<Declaration> {
        vec![Declaration::writes(TOOL)]
    }

    async fn call(&self, _: &ToolCall) -> Outcome {
        let before = self.0.get();
        self.0.set(before + 1);
        Outcome::ok("effect executed").observed(before.to_string(), (before + 1).to_string())
    }
}

struct Fixture {
    harness: Harness,
    effects: Rc<Cell<u32>>,
    events: Rc<RefCell<Vec<Event>>>,
}

impl Fixture {
    fn new() -> Self {
        let effects = Rc::new(Cell::new(0));
        let events = Rc::new(RefCell::new(Vec::new()));
        let sink = events.clone();
        let harness = Harness::new(
            "Permission lifetime fixture",
            Limits {
                max_relances: 0,
                ..Limits::default()
            },
            Rc::new(Asking(Cell::new(0))),
            Rc::new(EffectBox(effects.clone())),
            move |event| sink.borrow_mut().push(event),
        )
        .with_grants(Grants::new());
        Self {
            harness,
            effects,
            events,
        }
    }

    fn send(&self) {
        block_on(self.harness.send("write if permitted"));
    }

    fn ask(&self) -> u64 {
        self.send();
        assert_eq!(self.effects.get(), 0, "une question ne produit aucun effet");
        let pending = self.harness.pending_permissions();
        assert_eq!(pending.len(), 1, "une question est réellement en attente");
        assert_eq!(pending[0].1, TOOL);
        assert!(self.events.borrow().iter().any(|event| matches!(
            event,
            Event::PermissionRequest { id, tool } if *id == pending[0].0 && tool == TOOL
        )));
        pending[0].0
    }

    fn assert_no_successful_answer(&self, id: u64) {
        assert!(
            !self.events.borrow().iter().any(|event| matches!(
                event,
                Event::PermissionAnswered { id: got, granted: true, .. } if *got == id
            )),
            "une réponse obsolète ne doit pas être publiée comme accordée"
        );
    }
}

fn scope(person: &str, project: &str) -> Perimetre {
    Perimetre::nouveau(person, project)
}

fn revoke() -> Grants {
    let mut grants = Grants::new();
    grants.put(Grant::refused(TOOL, "person", "newer revocation"));
    grants
}

#[derive(Clone, Copy, Debug)]
enum Restore {
    Conservative,
    Trusted,
    Untrusted,
}

const RESTORES: [Restore; 3] = [Restore::Conservative, Restore::Trusted, Restore::Untrusted];

fn restore(via: Restore, harness: &Harness, snapshot: Snapshot) {
    match via {
        Restore::Conservative => harness.restore(snapshot),
        Restore::Trusted => harness.restore_trusted(snapshot),
        Restore::Untrusted => harness.restore_untrusted(snapshot),
    }
}

#[cfg_attr(not(target_arch = "wasm32"), test)]
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
fn same_context_and_same_scope_keep_the_question_answerable() {
    let f = Fixture::new();
    f.harness.perimetre(scope("alice", "project-a"));
    let id = f.ask();
    f.harness.perimetre(scope("alice", "project-a"));
    assert!(f.harness.answer_permission(id, true));
    assert!(f.harness.pending_permissions().is_empty());
    f.send();
    assert_eq!(f.effects.get(), 1, "l'accord courant reste fonctionnel");
    assert!(
        !f.harness.answer_permission(id, true),
        "réponse non rejouable"
    );
}

#[cfg_attr(not(target_arch = "wasm32"), test)]
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
fn unknown_question_does_not_change_permissions_or_the_pending_question() {
    let f = Fixture::new();
    let id = f.ask();
    let before = f.harness.pending_permissions();
    assert!(!f.harness.answer_permission(id + 100, true));
    assert_eq!(f.harness.pending_permissions(), before);
    assert_eq!(f.effects.get(), 0);
    f.assert_no_successful_answer(id + 100);
    assert!(f.harness.answer_permission(id, false));
    f.send();
    assert_eq!(f.effects.get(), 0, "la réponse inconnue n'a rien accordé");
}

#[cfg_attr(not(target_arch = "wasm32"), test)]
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
fn a_newer_revocation_cannot_be_overwritten_by_the_old_question() {
    let f = Fixture::new();
    let id = f.ask();
    f.harness.set_grants(revoke());
    let accepted = f.harness.answer_permission(id, true);
    // Compter l'effet avant d'asserter le booléen : la contre-épreuve observe
    // aussi le monde réel de la doublure si l'ancienne réponse est acceptée.
    f.send();
    assert_eq!(
        f.effects.get(),
        0,
        "la révocation plus récente doit rester effective"
    );
    assert!(!accepted, "l'ancienne question est obsolète");
    f.assert_no_successful_answer(id);
}

#[cfg_attr(not(target_arch = "wasm32"), test)]
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
fn a_restored_revocation_cannot_be_overwritten_by_the_old_question() {
    for via in RESTORES {
        let f = Fixture::new();
        let id = f.ask();
        let mut snapshot = f.harness.snapshot();
        snapshot.revoked = vec![TOOL.into()];
        restore(via, &f.harness, snapshot);
        let accepted = f.harness.answer_permission(id, true);
        f.send();
        assert_eq!(
            f.effects.get(),
            0,
            "{via:?} : le retrait restauré ne ressuscite pas"
        );
        assert!(
            !accepted,
            "{via:?} : une ancienne question ne vaut plus consentement"
        );
        f.assert_no_successful_answer(id);
    }
}

#[cfg_attr(not(target_arch = "wasm32"), test)]
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
fn any_accepted_restore_requires_a_new_question_even_without_revocations() {
    for via in RESTORES {
        let f = Fixture::new();
        let old = f.ask();
        let mut snapshot = f.harness.snapshot();
        snapshot.transcript = vec![Message::user("replacement conversation")];
        restore(via, &f.harness, snapshot);
        assert_eq!(
            f.harness.transcript(),
            vec![Message::user("replacement conversation")],
            "{via:?} : restauration acceptée"
        );
        let accepted = f.harness.answer_permission(old, true);
        f.send();
        assert_eq!(f.effects.get(), 0, "{via:?} : la reprise n'est pas un oui");
        assert!(!accepted, "{via:?} : question d'avant la reprise");
        f.assert_no_successful_answer(old);
        let pending = f.harness.pending_permissions();
        assert_eq!(pending.len(), 1);
        assert!(
            pending[0].0 > old,
            "{via:?} : les identifiants ne sont jamais réutilisés"
        );
        assert!(f.harness.answer_permission(pending[0].0, true));
        f.send();
        assert_eq!(
            f.effects.get(),
            1,
            "{via:?} : une nouvelle question peut être accordée"
        );
    }
}

#[cfg_attr(not(target_arch = "wasm32"), test)]
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
fn rejected_restore_does_not_invalidate_a_current_question() {
    for via in RESTORES {
        let f = Fixture::new();
        let id = f.ask();
        let before = f.harness.transcript();
        let mut snapshot = f.harness.snapshot();
        snapshot.version += 1;
        snapshot.transcript = vec![Message::user("must not be restored")];
        restore(via, &f.harness, snapshot);
        assert_eq!(
            f.harness.transcript(),
            before,
            "{via:?} : restauration refusée"
        );
        assert!(
            f.harness.answer_permission(id, true),
            "{via:?} : pas de transition acceptée"
        );
        f.send();
        assert_eq!(f.effects.get(), 1);
    }
}

#[cfg_attr(not(target_arch = "wasm32"), test)]
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
fn scope_change_invalidates_the_question_even_without_a_seen_ledger() {
    for (person, project) in [("alice", "project-b"), ("bob", "project-a")] {
        let f = Fixture::new();
        f.harness.perimetre(scope("alice", "project-a"));
        let old = f.ask();
        f.harness.perimetre(scope(person, project));
        let accepted = f.harness.answer_permission(old, true);
        f.send();
        assert_eq!(
            f.effects.get(),
            0,
            "ancien consentement appliqué à {person}/{project}"
        );
        assert!(!accepted, "la question du périmètre précédent est obsolète");
        f.assert_no_successful_answer(old);
        let pending = f.harness.pending_permissions();
        assert_eq!(pending.len(), 1);
        assert!(pending[0].0 > old, "pas de recyclage d'id à la bascule");
        assert!(f.harness.answer_permission(pending[0].0, true));
        f.send();
        assert_eq!(
            f.effects.get(),
            1,
            "le nouveau périmètre peut demander son propre accord"
        );
    }
}

#[cfg_attr(not(target_arch = "wasm32"), test)]
#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
fn changing_scope_away_and_back_does_not_revalidate_an_old_question() {
    let f = Fixture::new();
    f.harness.perimetre(scope("alice", "project-a"));
    let old = f.ask();
    f.harness.perimetre(scope("alice", "project-b"));
    f.harness.perimetre(scope("alice", "project-a"));
    let accepted = f.harness.answer_permission(old, true);
    f.send();
    assert_eq!(
        f.effects.get(),
        0,
        "le retour à A ne réanime pas la vieille question"
    );
    assert!(!accepted);
    let pending = f.harness.pending_permissions();
    assert_eq!(pending.len(), 1);
    assert!(pending[0].0 > old);
}
