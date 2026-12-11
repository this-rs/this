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

use this_agent::evidence::{Declaration, Effect};
use this_agent::substrate::{Grant, Grants};

use crate::event::Outcome;
use crate::ports::{Cancel, Toolbox};
use crate::session::Out;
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
    pub cancel: Cancel,
}

impl DelegateToolbox {
    /// Construit la boîte de délégation.
    ///
    /// `depth` = 0 pour le harnais de premier niveau. L'outil est offert tant que
    /// `depth < max_depth` et que `enabled` est vrai.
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

    /// Filtre les specs de l'outillage parent pour ne garder que celles demandées.
    fn child_specs(parent_specs: &[ToolSpec], requested_tools: &[String]) -> Vec<ToolSpec> {
        parent_specs
            .iter()
            .filter(|spec| requested_tools.iter().any(|t| t == &spec.name))
            .cloned()
            .collect()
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
        Some(other) => {
            return Err(format!(
                "mode « {other} » inconnu : attendu ou detache"
            ))
        }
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
            Err(motif) => {
                return Outcome::invalid_arguments(
                    format!("delegate : {motif}"),
                    motif,
                )
            }
        };

        // Vérifier que les outils demandés existent chez le parent.
        let parent_specs = self.harness.toolbox.specs();
        let available = Self::child_specs(&parent_specs, &args.tools);
        let missing: Vec<&str> = args
            .tools
            .iter()
            .filter(|t| !parent_specs.iter().any(|s| &s.name == *t))
            .map(String::as_str)
            .collect();

        if !missing.is_empty() {
            return Outcome::invalid_arguments(
                format!(
                    "outils absents du parent : {}",
                    missing.join(", ")
                ),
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

        // Le mode attendu est implémenté par le step 2, le mode détaché par le step 3.
        // Pour l'instant, on rend un placeholder qui valide la construction.
        let _ = available;
        let _ = child_grants;
        let _ = args;

        Outcome::ok("delegate: construction validée (exécution non encore implémentée)")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use crate::event::Outcome;
    use crate::ports::Cancel;
    use crate::wire::ToolSpec;
    use serde_json::json;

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

        fn with_grants(mut self, grants: Grants) -> Self {
            self.grants = Some(grants);
            self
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
            cancel: Cancel::new(),
        })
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
        let toolbox: Rc<dyn Toolbox> = Rc::new(FakeToolbox::new(&["read_file", "write_file", "shell"]));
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
        assert!(outcome.refused.is_none());
        assert!(outcome.failed.is_none());
        assert!(outcome.text.contains("validée"));
    }
}
