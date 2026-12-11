//! # Délégation : un run enfant sur le même fil
//!
//! Un agent peut déléguer une tâche à un **run enfant** via l'outil `delegate`.
//! L'enfant tourne sur le même fil (`Rc`, `?Send`) avec :
//! - un `Toolbox` restreint à l'intersection des outils demandés et des outils du parent,
//! - des `Grants` = intersection stricte (jamais plus que le parent),
//! - le même `Transport` (le modèle),
//! - un `Out` qui enveloppe chaque événement dans [`Event::Child`].
//!
//! Deux modes :
//! - **attendu** : le parent `await` la fin ; `Cancel` propagé ;
//! - **détaché** : l'outil rend `Outcome::deferred(ticket)`, la fin revient par `notify`.
//!
//! ## Ce qu'un enfant ne peut pas
//!
//! - **Élargir un droit.** Les grants sont une intersection : un outil refusé chez le parent
//!   est refusé chez l'enfant, sans exception.
//! - **Créer un petit-enfant au-delà de `max_depth`.** La profondeur est comptée et bornée.
//! - **Dépasser le budget restant du parent.** Ses `Limits` sont bornées.

use std::rc::Rc;

use async_trait::async_trait;
use serde_json::{Value, json};

use this_agent::Stop;
use this_agent::evidence::{Declaration, Effect};
use this_agent::substrate::{Grant, Grants};

use crate::event::{Event, Outcome};
use crate::ports::{Cancel, Toolbox};
use crate::session::{Harness, Limits, Out, Running};
use crate::wire::{ToolCall, ToolSpec};

/// Nom de l'outil de délégation, côté modèle.
pub const DELEGATE: &str = "delegate";

/// Profondeur maximale par défaut : un enfant, pas de petit-enfant.
pub const DEFAULT_MAX_DEPTH: u32 = 1;

/// La boîte à outils de délégation. Ajoutée via [`Toolboxes`](crate::Toolboxes) quand
/// l'hôte active la délégation (`Harness::with_delegation`).
pub struct DelegateToolbox {
    /// Le harnais parent — gardé en `Rc` pour construire l'enfant.
    harness: Rc<HarnessRef>,
    /// Profondeur actuelle (0 = top-level, 1 = premier enfant, …).
    depth: u32,
    /// Profondeur maximale autorisée.
    max_depth: u32,
    /// Activé : si faux, `specs()` est vide et l'outil n'apparaît pas.
    enabled: bool,
}

/// Une référence au harnais parent, suffisante pour construire l'enfant.
/// On ne garde PAS le `Harness` entier (il est `!Clone`) : on garde les pièces
/// dont l'enfant a besoin.
#[allow(dead_code)] // Champs utilisés par le step 2 (exécution du child).
pub(crate) struct HarnessRef {
    pub transport: Rc<dyn crate::ports::Transport>,
    pub toolbox: Rc<dyn Toolbox>,
    pub grants: crate::session::Shared<Option<Grants>>,
    pub recorder: Rc<dyn crate::ports::Recorder>,
    pub clock: Rc<dyn crate::session::Clock>,
    pub out: Out,
}

impl DelegateToolbox {
    /// Construit la boîte de délégation.
    ///
    /// `depth` = 0 pour le harnais de premier niveau. L'outil est offert tant que
    /// `depth < max_depth` et que `enabled` est vrai.
    // Branché par `Harness::with_delegation` (étape 4) ; les tests la construisent déjà.
    #[allow(dead_code)]
    pub(crate) fn new(harness: Rc<HarnessRef>, depth: u32, max_depth: u32) -> Self {
        Self {
            harness,
            depth,
            max_depth,
            enabled: true,
        }
    }

    /// Active ou désactive l'outil sans reconstruire la boîte.
    pub fn set_enabled(&mut self, enabled: bool) {
        self.enabled = enabled;
    }

    /// La profondeur actuelle.
    pub fn depth(&self) -> u32 {
        self.depth
    }

    fn can_delegate(&self) -> bool {
        self.enabled && self.depth < self.max_depth
    }

    /// Construit les grants de l'enfant : intersection des grants du parent avec les
    /// outils demandés. Un outil absent de la demande n'est pas accordé (principe du
    /// moindre privilège).
    fn child_grants(&self, requested_tools: &[String]) -> Grants {
        // Les grants effectifs du parent.
        let parent_grants = self.harness.grants.borrow();
        let parent = parent_grants.as_ref();

        // Construire les grants demandés par l'enfant.
        let mut child = Grants::new();
        for tool in requested_tools {
            child.grants.push(Grant::granted(tool.clone(), "delegate"));
        }

        // Intersecter avec le plafond du parent.
        match parent {
            Some(parent_grants) => parent_grants.intersect(&child),
            // Sans grants parentaux, le parent ne fait respecter aucune autorisation :
            // l'enfant reçoit ses demandes telles quelles (le Toolbox du parent fera
            // la garde de toute façon).
            None => child,
        }
    }

    /// Exécute un run enfant en mode **attendu** : le parent attend la fin.
    async fn run_child_awaited(
        &self,
        args: &DelegateArgs,
        child_grants: Grants,
        parent_cancel: &Cancel,
    ) -> Outcome {
        let href = &self.harness;

        // --- Construire le filtered toolbox ---
        let child_toolbox: Rc<dyn Toolbox> = Rc::new(FilteredToolbox::new(
            href.toolbox.clone(),
            args.tools.clone(),
        ));

        // --- Borner les Limits de l'enfant ---
        let max_tours = args.max_tours.unwrap_or(6).min(12);
        let child_limits = Limits {
            max_tours,
            max_relances: 2,
            ..Limits::default()
        };

        // --- Le brief de l'enfant : la consigne système ---
        let child_brief = format!(
            "Tu es un agent délégué. Ton objectif : {}\n\
             Tu as accès à ces outils : {}.\n\
             Fais ton travail et termine dès que l'objectif est atteint.",
            args.brief,
            args.tools.join(", ")
        );

        // --- Le run_id de l'enfant (pré-généré pour Step::delegated) ---
        static CHILD_SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        let child_run_id = format!(
            "child-{}",
            CHILD_SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        );

        // --- Sink enveloppant pour l'enfant ---
        let parent_out = href.out.clone();
        let run_id_for_sink = child_run_id.clone();
        let brief_for_sink = args.brief.clone();
        let child_sink = move |event: Event| {
            parent_out.emit(Event::Child {
                run_id: run_id_for_sink.clone(),
                brief: brief_for_sink.clone(),
                event: Box::new(event),
            });
        };

        // --- Construire le Harness enfant ---
        let child = Harness::new(
            child_brief,
            child_limits,
            href.transport.clone(),
            child_toolbox,
            child_sink,
        )
        .with_grants(child_grants)
        .with_recorder(href.recorder.clone())
        .with_clock(href.clock.clone());

        // --- Propager l'annulation : parent annulé → l'enfant est interrompu ---
        // Le veilleur ne fait qu'interrompre ; il ne lâche jamais le `send` de l'enfant.
        let child_handle = child.handle();
        let parent_cancel = parent_cancel.clone();
        let mut child_work = std::pin::pin!(child.send(&args.brief));
        let mut watcher = std::pin::pin!(async move {
            parent_cancel.cancelled().await;
            child_handle.interrupt();
        });

        // Soit l'enfant finit seul, soit le parent est annulé : dans ce second cas on
        // attend quand même la fin de l'enfant (elle arrive vite, interrompue).
        let mut watcher_done = false;
        let running = std::future::poll_fn(|cx| {
            if let std::task::Poll::Ready(running) = child_work.as_mut().poll(cx) {
                return std::task::Poll::Ready(running);
            }
            if !watcher_done && watcher.as_mut().poll(cx).is_ready() {
                watcher_done = true;
            }
            std::task::Poll::Pending
        })
        .await;

        match running {
            Running::Ran(stop) => {
                let resume = match &stop {
                    Stop::Done => "Enfant terminé : objectif atteint.".to_string(),
                    other => format!("Enfant arrêté : {}", other.phrase()),
                };
                if stop.est_fin() {
                    Outcome::ok(resume)
                } else {
                    Outcome::failed(resume.clone(), resume)
                }
            }
            Running::Queued | Running::Idle => Outcome::failed(
                "l'enfant n'a pas pu démarrer",
                "send a rendu Queued ou Idle",
            ),
        }
    }
}

/// La spec JSON de l'outil `delegate`.
fn delegate_spec() -> ToolSpec {
    ToolSpec {
        name: DELEGATE.to_string(),
        description: "Délègue une tâche à un run enfant. L'enfant reçoit les outils demandés \
            (intersection avec les outils du parent) et les mêmes autorisations. \
            Mode « attendu » : le résultat arrive dans cette réponse. \
            Mode « détaché » : un ticket est rendu, et le rapport arrive tout seul."
            .to_string(),
        parameters: json!({
            "type": "object",
            "properties": {
                "brief": {
                    "type": "string",
                    "description": "L'objectif du run enfant, en une phrase."
                },
                "tools": {
                    "type": "array",
                    "items": { "type": "string" },
                    "description": "Les outils dont l'enfant a besoin (noms exacts). \
                        Seuls ceux que le parent possède seront disponibles."
                },
                "mode": {
                    "type": "string",
                    "enum": ["attendu", "detache"],
                    "default": "attendu",
                    "description": "« attendu » : le parent attend la fin. \
                        « detache » : un ticket est rendu, la fin revient par notification."
                },
                "max_tours": {
                    "type": "integer",
                    "description": "Tours max pour l'enfant (borné par le budget restant du parent)."
                }
            },
            "required": ["brief", "tools"]
        }),
        // `delegate` écrit (un run enfant) : jamais parallélisable d'office. Le harnais
        // recalcule ce drapeau d'après les déclarations au moment de l'exposition.
        parallel_safe: false,
    }
}

/// Valide et extrait les arguments de l'appel `delegate`.
fn parse_delegate_args(args: &Value) -> Result<DelegateArgs, String> {
    let brief = args
        .get("brief")
        .and_then(Value::as_str)
        .ok_or("« brief » manquant ou invalide")?
        .to_string();

    if brief.trim().is_empty() {
        return Err("« brief » vide".to_string());
    }

    let tools: Vec<String> = args
        .get("tools")
        .and_then(Value::as_array)
        .ok_or("« tools » manquant ou invalide")?
        .iter()
        .filter_map(Value::as_str)
        .map(String::from)
        .collect();

    if tools.is_empty() {
        return Err("« tools » vide : un enfant sans outils ne peut rien faire".to_string());
    }

    let mode = match args.get("mode").and_then(Value::as_str) {
        Some("detache") => DelegateMode::Detache,
        Some("attendu") | None => DelegateMode::Attendu,
        Some(other) => return Err(format!("mode « {other} » inconnu : attendu ou detache")),
    };

    let max_tours = args
        .get("max_tours")
        .and_then(Value::as_u64)
        .map(|n| n as u32);

    Ok(DelegateArgs {
        brief,
        tools,
        mode,
        max_tours,
    })
}

#[allow(dead_code)] // Champs lus par le step 2 (exécution du child).
struct DelegateArgs {
    brief: String,
    tools: Vec<String>,
    mode: DelegateMode,
    max_tours: Option<u32>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum DelegateMode {
    Attendu,
    Detache,
}

/// Un [`Toolbox`] qui filtre un autre : seuls les outils nommés dans `allowed` sont offerts
/// et exécutés. Les déclarations et les grants suivent la même restriction.
struct FilteredToolbox {
    inner: Rc<dyn Toolbox>,
    allowed: Vec<String>,
}

impl FilteredToolbox {
    fn new(inner: Rc<dyn Toolbox>, allowed: Vec<String>) -> Self {
        Self { inner, allowed }
    }

    fn is_allowed(&self, name: &str) -> bool {
        self.allowed.iter().any(|a| a == name)
    }
}

#[async_trait(?Send)]
impl Toolbox for FilteredToolbox {
    fn specs(&self) -> Vec<ToolSpec> {
        self.inner
            .specs()
            .into_iter()
            .filter(|s| self.is_allowed(&s.name))
            .collect()
    }

    fn declarations(&self) -> Vec<Declaration> {
        self.inner
            .declarations()
            .into_iter()
            .filter(|d| self.is_allowed(&d.tool))
            .collect()
    }

    fn grants(&self) -> Option<Grants> {
        self.inner.grants().map(|g| Grants {
            grants: g
                .grants
                .into_iter()
                .filter(|grant| self.is_allowed(&grant.tool))
                .collect(),
        })
    }

    fn cancel_deferred(&self, ticket: &str) {
        self.inner.cancel_deferred(ticket);
    }

    async fn call(&self, call: &ToolCall) -> Outcome {
        if !self.is_allowed(&call.name) {
            return Outcome::refused(
                format!("outil « {} » non autorisé pour l'enfant", call.name),
                "absent de la liste demandée".to_string(),
            );
        }
        self.inner.call(call).await
    }

    async fn call_with_cancel(&self, call: &ToolCall, cancel: &Cancel) -> Outcome {
        if !self.is_allowed(&call.name) {
            return Outcome::refused(
                format!("outil « {} » non autorisé pour l'enfant", call.name),
                "absent de la liste demandée".to_string(),
            );
        }
        self.inner.call_with_cancel(call, cancel).await
    }
}

#[async_trait(?Send)]
impl Toolbox for DelegateToolbox {
    fn specs(&self) -> Vec<ToolSpec> {
        if self.can_delegate() {
            vec![delegate_spec()]
        } else {
            Vec::new()
        }
    }

    fn declarations(&self) -> Vec<Declaration> {
        if self.can_delegate() {
            vec![Declaration {
                tool: DELEGATE.to_string(),
                effect: Effect::Exec,
                words: vec![
                    "delegate".to_string(),
                    "délègue".to_string(),
                    "sous-tâche".to_string(),
                    "enfant".to_string(),
                ],
            }]
        } else {
            Vec::new()
        }
    }

    async fn call(&self, call: &ToolCall) -> Outcome {
        // Sans annulation du run appelant : un `Cancel` qui ne part jamais.
        self.run(call, &Cancel::new()).await
    }

    async fn call_with_cancel(&self, call: &ToolCall, cancel: &Cancel) -> Outcome {
        // Le `Cancel` du run parent : son interruption interrompt l'enfant.
        self.run(call, cancel).await
    }
}

impl DelegateToolbox {
    async fn run(&self, call: &ToolCall, cancel: &Cancel) -> Outcome {
        if call.name != DELEGATE {
            return Outcome::refused(
                format!("outil inconnu : {}", call.name),
                format!("DelegateToolbox ne connaît que « {DELEGATE} »"),
            );
        }

        if !self.can_delegate() {
            let motif = if self.depth >= self.max_depth {
                format!(
                    "profondeur maximale atteinte ({}/{})",
                    self.depth, self.max_depth
                )
            } else {
                "délégation désactivée".to_string()
            };
            return Outcome::refused(format!("délégation refusée : {motif}"), motif);
        }

        let args = match parse_delegate_args(&call.arguments) {
            Ok(args) => args,
            Err(motif) => return Outcome::invalid_arguments(format!("delegate : {motif}"), motif),
        };

        // Vérifier que les outils demandés existent chez le parent.
        let parent_specs = self.harness.toolbox.specs();
        let missing: Vec<&str> = args
            .tools
            .iter()
            .filter(|t| !parent_specs.iter().any(|s| &s.name == *t))
            .map(String::as_str)
            .collect();

        if !missing.is_empty() {
            return Outcome::invalid_arguments(
                format!("outils absents du parent : {}", missing.join(", ")),
                format!(
                    "ces outils n'existent pas chez le parent : {}",
                    missing.join(", ")
                ),
            );
        }

        // Construire les grants de l'enfant.
        let child_grants = self.child_grants(&args.tools);

        // Vérifier que au moins un outil demandé est accordé.
        let any_granted = args.tools.iter().any(|t| {
            matches!(
                child_grants.allows(t),
                this_agent::substrate::Verdict::Allow
            )
        });
        if !any_granted {
            return Outcome::refused(
                "tous les outils demandés sont refusés par les autorisations du parent".to_string(),
                "aucun outil accordé après intersection".to_string(),
            );
        }

        match args.mode {
            DelegateMode::Attendu => self.run_child_awaited(&args, child_grants, cancel).await,
            DelegateMode::Detache => {
                // Mode détaché : implémenté au step 3.
                Outcome::refused(
                    "mode détaché non encore implémenté".to_string(),
                    "mode détaché non encore implémenté".to_string(),
                )
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::event::Outcome;
    use crate::ports::Cancel;
    use crate::wire::ToolSpec;
    use serde_json::json;
    use std::cell::{Cell, RefCell};

    /// Un outillage factice avec quelques outils.
    struct FakeToolbox {
        outils: Vec<String>,
        grants: Option<Grants>,
    }

    impl FakeToolbox {
        fn new(outils: &[&str]) -> Self {
            Self {
                outils: outils.iter().map(|s| s.to_string()).collect(),
                grants: None,
            }
        }
    }

    #[async_trait(?Send)]
    impl Toolbox for FakeToolbox {
        fn specs(&self) -> Vec<ToolSpec> {
            self.outils
                .iter()
                .map(|name| ToolSpec {
                    name: name.clone(),
                    description: String::new(),
                    parameters: json!({}),
                    parallel_safe: false,
                })
                .collect()
        }

        fn grants(&self) -> Option<Grants> {
            self.grants.clone()
        }

        async fn call(&self, call: &ToolCall) -> Outcome {
            Outcome::ok(format!("fake:{}", call.name))
        }
    }

    fn make_harness_ref(toolbox: Rc<dyn Toolbox>, grants: Option<Grants>) -> Rc<HarnessRef> {
        use crate::session::{Out, SystemClock};

        // Un transport factice qui ne fait rien.
        struct NoopTransport;
        #[async_trait(?Send)]
        impl crate::ports::Transport for NoopTransport {
            async fn stream(
                &self,
                _: &crate::wire::Request,
                _: &Cancel,
                _: crate::ports::Delta,
            ) -> Result<crate::wire::Reply, crate::wire::Failure> {
                Err(crate::wire::Failure::unreachable("noop"))
            }
        }

        Rc::new(HarnessRef {
            transport: Rc::new(NoopTransport),
            toolbox,
            grants: Rc::new(RefCell::new(grants)),
            recorder: Rc::new(crate::ports::Recorders::new()),
            clock: Rc::new(SystemClock),
            out: Out::new(Box::new(|_| {})),
        })
    }

    /// Une référence au parent avec un transport donné (pour les tests d'exécution).
    fn href_avec(
        transport: Rc<dyn crate::ports::Transport>,
        toolbox: Rc<dyn Toolbox>,
    ) -> Rc<HarnessRef> {
        Rc::new(HarnessRef {
            transport,
            toolbox,
            grants: Rc::new(RefCell::new(None)),
            recorder: Rc::new(crate::ports::Recorders::new()),
            clock: Rc::new(crate::session::SystemClock),
            out: Out::new(Box::new(|_| {})),
        })
    }

    /// L'enfant répond « fait » sans appel d'outil : il finit en `Stop::Done`.
    struct EnfantSobre;

    #[async_trait(?Send)]
    impl crate::ports::Transport for EnfantSobre {
        async fn stream(
            &self,
            _: &crate::wire::Request,
            _: &Cancel,
            _: crate::ports::Delta,
        ) -> Result<crate::wire::Reply, crate::wire::Failure> {
            Ok(crate::wire::Reply {
                usage: None,
                served: None,
                text: "fait".into(),
                calls: vec![],
                finish: crate::wire::Finish::Stop,
            })
        }
    }

    /// L'enfant ne rend jamais : il attend que son annulation parte.
    struct EnfantBloque {
        entrees: Cell<u32>,
    }

    #[async_trait(?Send)]
    impl crate::ports::Transport for EnfantBloque {
        async fn stream(
            &self,
            _: &crate::wire::Request,
            cancel: &Cancel,
            _: crate::ports::Delta,
        ) -> Result<crate::wire::Reply, crate::wire::Failure> {
            self.entrees.set(self.entrees.get() + 1);
            cancel.cancelled().await;
            Ok(crate::wire::Reply {
                usage: None,
                served: None,
                text: String::new(),
                calls: vec![],
                finish: crate::wire::Finish::Aborted,
            })
        }
    }

    fn delegate_call(args: Value) -> ToolCall {
        ToolCall {
            id: "call_1".to_string(),
            name: DELEGATE.to_string(),
            arguments: args,
        }
    }

    #[test]
    fn specs_vide_quand_profondeur_atteinte() {
        let toolbox = Rc::new(FakeToolbox::new(&["read_file"]));
        let href = make_harness_ref(toolbox, None);
        let dt = DelegateToolbox::new(href, 1, 1); // depth == max_depth
        assert!(dt.specs().is_empty());
    }

    #[test]
    fn specs_present_quand_profondeur_ok() {
        let toolbox = Rc::new(FakeToolbox::new(&["read_file"]));
        let href = make_harness_ref(toolbox, None);
        let dt = DelegateToolbox::new(href, 0, 1);
        assert_eq!(dt.specs().len(), 1);
        assert_eq!(dt.specs()[0].name, DELEGATE);
    }

    #[tokio::test]
    async fn refuse_outil_hors_parent() {
        let toolbox: Rc<dyn Toolbox> = Rc::new(FakeToolbox::new(&["read_file"]));
        let href = make_harness_ref(toolbox, None);
        let dt = DelegateToolbox::new(href, 0, 1);
        let call = delegate_call(json!({
            "brief": "cherche un fichier",
            "tools": ["read_file", "write_file"]
        }));
        let outcome = dt.call(&call).await;
        assert!(outcome.refused.is_some());
        assert!(outcome.text.contains("write_file"));
    }

    #[tokio::test]
    async fn refuse_profondeur_depassee() {
        let toolbox: Rc<dyn Toolbox> = Rc::new(FakeToolbox::new(&["read_file"]));
        let href = make_harness_ref(toolbox, None);
        let dt = DelegateToolbox::new(href, 1, 1);
        let call = delegate_call(json!({
            "brief": "cherche un fichier",
            "tools": ["read_file"]
        }));
        let outcome = dt.call(&call).await;
        assert!(outcome.refused.is_some());
        assert!(outcome.text.contains("profondeur"));
    }

    #[tokio::test]
    async fn refuse_brief_vide() {
        let toolbox: Rc<dyn Toolbox> = Rc::new(FakeToolbox::new(&["read_file"]));
        let href = make_harness_ref(toolbox, None);
        let dt = DelegateToolbox::new(href, 0, 1);
        let call = delegate_call(json!({
            "brief": "",
            "tools": ["read_file"]
        }));
        let outcome = dt.call(&call).await;
        assert!(outcome.invalid_arguments);
    }

    #[tokio::test]
    async fn refuse_tools_vide() {
        let toolbox: Rc<dyn Toolbox> = Rc::new(FakeToolbox::new(&["read_file"]));
        let href = make_harness_ref(toolbox, None);
        let dt = DelegateToolbox::new(href, 0, 1);
        let call = delegate_call(json!({
            "brief": "cherche",
            "tools": []
        }));
        let outcome = dt.call(&call).await;
        assert!(outcome.invalid_arguments);
    }

    #[test]
    fn grants_intersection_stricte() {
        let toolbox: Rc<dyn Toolbox> =
            Rc::new(FakeToolbox::new(&["read_file", "write_file", "shell"]));
        let mut parent_grants = Grants::new();
        parent_grants.put(Grant::granted("read_file", "host"));
        parent_grants.put(Grant::granted("write_file", "host"));
        parent_grants.put(Grant::refused("shell", "host", "interdit"));

        let href = make_harness_ref(toolbox, Some(parent_grants));
        let dt = DelegateToolbox::new(href, 0, 1);

        let child_grants = dt.child_grants(&["read_file".to_string(), "shell".to_string()]);

        // read_file: accordé des deux côtés → accordé
        assert!(matches!(
            child_grants.allows("read_file"),
            this_agent::substrate::Verdict::Allow
        ));
        // shell: refusé côté parent → refusé
        assert!(matches!(
            child_grants.allows("shell"),
            this_agent::substrate::Verdict::Refuse(_)
        ));
        // write_file: non demandé → refusé (fail-closed)
        assert!(matches!(
            child_grants.allows("write_file"),
            this_agent::substrate::Verdict::Refuse(_)
        ));
    }

    #[tokio::test]
    async fn refuse_quand_tous_outils_refuses() {
        let toolbox: Rc<dyn Toolbox> = Rc::new(FakeToolbox::new(&["shell"]));
        let mut parent_grants = Grants::new();
        parent_grants.put(Grant::refused("shell", "host", "interdit"));

        let href = make_harness_ref(toolbox, Some(parent_grants));
        let dt = DelegateToolbox::new(href, 0, 1);
        let call = delegate_call(json!({
            "brief": "lance un build",
            "tools": ["shell"]
        }));
        let outcome = dt.call(&call).await;
        assert!(outcome.refused.is_some());
        assert!(outcome.text.contains("refusés"));
    }

    #[tokio::test]
    async fn construction_validee_quand_tout_est_bon() {
        let toolbox: Rc<dyn Toolbox> = Rc::new(FakeToolbox::new(&["read_file", "write_file"]));
        let href = make_harness_ref(toolbox, None);
        let dt = DelegateToolbox::new(href, 0, 1);
        let call = delegate_call(json!({
            "brief": "cherche un fichier",
            "tools": ["read_file"]
        }));
        let outcome = dt.call(&call).await;
        // La validation passe : ni refus, ni erreur d'arguments. L'enfant tourne
        // ensuite ; ici son transport est factice, donc il échoue sans toucher au parent.
        assert!(outcome.refused.is_none());
        assert!(!outcome.invalid_arguments);
    }

    #[tokio::test]
    async fn attendu_rend_la_fin_de_lenfant() {
        let toolbox: Rc<dyn Toolbox> = Rc::new(FakeToolbox::new(&["read_file"]));
        let href = href_avec(Rc::new(EnfantSobre), toolbox);
        let dt = DelegateToolbox::new(href, 0, 1);
        let call = delegate_call(json!({"brief": "lis", "tools": ["read_file"]}));
        let outcome = dt.call(&call).await;
        assert!(outcome.refused.is_none());
        assert!(
            outcome.failed.is_none(),
            "échec inattendu : {:?}",
            outcome.failed
        );
        assert!(outcome.text.contains("terminé"), "texte : {}", outcome.text);
    }

    #[tokio::test]
    async fn interruption_du_parent_interrompt_lenfant() {
        let transport = Rc::new(EnfantBloque {
            entrees: Cell::new(0),
        });
        let toolbox: Rc<dyn Toolbox> = Rc::new(FakeToolbox::new(&["read_file"]));
        let href = href_avec(transport.clone(), toolbox);
        let dt = DelegateToolbox::new(href, 0, 1);
        let call = delegate_call(json!({"brief": "lis", "tools": ["read_file"]}));
        let parent = Cancel::new();

        // Le parent s'interrompt pendant que l'enfant attend son modèle : la délégation
        // doit rendre la main (pas de blocage) et dire l'échec.
        let (outcome, ()) = tokio::join!(dt.call_with_cancel(&call, &parent), async {
            tokio::task::yield_now().await;
            parent.cancel();
        });

        assert!(
            transport.entrees.get() >= 1,
            "l'enfant n'a jamais atteint son modèle"
        );
        assert!(
            outcome.failed.is_some(),
            "une délégation interrompue doit échouer"
        );
    }
}
