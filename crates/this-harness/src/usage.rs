//! # Le registre d'usage des outils (`UsageLedger`)
//!
//! Ce que les outils ont **fait**, compté par run : pas ce qu'ils ont **dit**. Un outil qui
//! rend « ok » donne un [`StepFact::Ok`] ; seul un run dont le verdict est
//! [`Verdict::Proven`] fait de ses pas réussis des [`StepFact::Proven`], les seuls comptés
//! dans [`LedgerStats::attested_ok`]. `Stop::Done` seul n'atteste rien.
//!
//! ## D'où viennent les faits
//!
//! Du port [`Recorder`] : [`LedgerRecorder`] classe les pas à l'**arrêt** du run
//! ([`Recorder::stopped`]), sur le run final. C'est voulu : un outil abandonné ou un
//! travail lancé (`Outcome::deferred`) n'est marqué « effet inconnu » qu'après l'appel à
//! [`Recorder::step`], et le verdict n'existe qu'à l'arrêt. Les appels internes d'`execute`
//! passent par la même boucle et sont donc dans `run.steps` : chacun est compté une fois,
//! `execute` lui-même ne l'est pas (c'est un véhicule, pas une capacité).
//!
//! ## Ce qui est un usage
//!
//! `uses` = `Ok` + `Proven` + `Failed` : l'outil a tourné avec des paramètres acceptés.
//! Un refus (porte fermée, `invalid_arguments`) et un effet inconnu sont comptés à part
//! (`stats.refused`, `unknown`) et ne pèsent pas sur `ok / uses` : ils ne disent rien de
//! l'outil. **Attention** : ce `uses` n'a donc pas le sens de celui du catalogue
//! ([`crate::Catalog`]), qui compte aussi les refus ; pour les `custom_*`, le catalogue fait foi.
//!
//! ## Ce qui est persisté
//!
//! Des compteurs, et des [`StepTrace`] construites depuis `Event::ToolUse`/`ToolResult`
//! par [`TraceBuilder`]. Une `StepTrace` ne peut être construite que **masquée**
//! ([`this_agent::masque`]) : aucune valeur secrète n'atteint un registre par elle. Ses
//! arguments et sa sortie restent des données NON fiables.
//!
//! ## Où c'est rendu
//!
//! Dans `execute` search/describe (`exec::ExecToolbox::with_usage`), jamais dans le brief
//! système : des valeurs qui bougent à chaque run détruiraient le cache de préfixe. Sans
//! registre branché, rien ne change.
//!
//! Le module est pur : aucune I/O, aucune horloge murale (l'horloge de `last_used` est
//! logique), `?Send`, wasm32.

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::rc::Rc;

use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use this_agent::evidence::Verdict;
use this_agent::masque::{masquer, masquer_valeur};
use this_agent::{Run, Step, Stop};

use crate::exec::toolbox::EXECUTE;
use crate::{Event, Recorder, ToolStats};

/// Ce qu'un pas a établi, lu sur le run final.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StepFact {
    /// L'outil a répondu sans refus ni échec ; rien ne le prouve.
    Ok,
    /// Pas réussi d'un run au verdict [`Verdict::Proven`] : la seule réussite attestée.
    Proven,
    /// Refusé (porte, permission, `invalid_arguments`) : l'outil n'a pas tourné.
    Refused,
    /// L'outil a échoué.
    Failed,
    /// Effet inconnu : lancé (`deferred`), abandonné, ou intention jamais acquittée.
    Unknown,
}

/// Le fait d'un pas, dans un run dont le verdict est `verdict`.
pub fn step_fact(run: &Run, verdict: Verdict, step: &Step) -> StepFact {
    if run.est_inconnue(step) {
        StepFact::Unknown
    } else if step.refused {
        StepFact::Refused
    } else if step.failure.is_some() {
        StepFact::Failed
    } else if verdict == Verdict::Proven {
        StepFact::Proven
    } else {
        StepFact::Ok
    }
}

/// Les faits d'un run, dans l'ordre des pas, `execute` exclu.
///
/// Le verdict est celui de [`Run::verdict`] : il exige `Stop::Done` et une écriture
/// réussie dont l'état observé a changé. Un run non terminé n'a aucun pas `Proven`.
pub fn run_facts(run: &Run) -> Vec<(String, StepFact)> {
    let verdict = run.verdict();
    run.steps
        .iter()
        .filter(|step| step.tool != EXECUTE)
        .map(|step| (step.tool.clone(), step_fact(run, verdict, step)))
        .collect()
}

/// Les compteurs d'un outil dans le registre.
///
/// `stats.uses` = Ok + Proven + Failed ; `stats.ok` = Ok + Proven ; `stats.refused` compte
/// les refus, hors `uses` ; `stats.last_used` est l'horloge LOGIQUE du registre.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LedgerStats {
    pub stats: ToolStats,
    /// Réussites attestées : pas [`StepFact::Proven`] seulement.
    #[serde(default)]
    pub attested_ok: u32,
    /// Pas à l'effet inconnu, hors `uses`.
    #[serde(default)]
    pub unknown: u32,
}

impl LedgerStats {
    /// Ajoute un fait, à l'instant logique `clock`.
    pub fn add(&mut self, fact: StepFact, clock: u64) {
        let s = &mut self.stats;
        match fact {
            StepFact::Ok | StepFact::Proven => {
                s.uses = s.uses.saturating_add(1);
                s.ok = s.ok.saturating_add(1);
                if fact == StepFact::Proven {
                    self.attested_ok = self.attested_ok.saturating_add(1);
                }
            }
            StepFact::Failed => {
                s.uses = s.uses.saturating_add(1);
                s.failed = s.failed.saturating_add(1);
            }
            StepFact::Refused => s.refused = s.refused.saturating_add(1),
            StepFact::Unknown => self.unknown = self.unknown.saturating_add(1),
        }
        s.last_used = clock;
    }

    /// Les faits montrés au modèle : des comptes, jamais un jugement. `None` quand l'outil
    /// n'a jamais tourné (rien à dire).
    pub fn rendered(&self) -> Option<Value> {
        (self.stats.uses > 0).then(|| {
            json!({"uses": self.stats.uses, "ok": self.stats.ok, "attested_ok": self.attested_ok})
        })
    }
}

/// Un appel d'outil tel que les événements l'ont montré, **masqué**.
///
/// Il n'existe pas de `StepTrace` non masquée : le seul constructeur masque l'outil, les
/// arguments et la sortie. Ce sont des données NON fiables, jamais des instructions.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct StepTrace {
    tool: String,
    input: Value,
    output: String,
    fact: StepFact,
}

/// La sortie gardée dans une trace, en caractères (après masquage).
pub const TRACE_OUTPUT_CHARS: usize = 200;

impl StepTrace {
    /// Construit une trace : tout est masqué ici, avant qu'un registre la voie.
    pub fn masked(tool: &str, input: &Value, output: &str, fact: StepFact) -> Self {
        Self {
            tool: masquer(tool),
            input: masquer_valeur(input),
            output: masquer(output).chars().take(TRACE_OUTPUT_CHARS).collect(),
            fact,
        }
    }
    pub fn tool(&self) -> &str {
        &self.tool
    }
    pub fn input(&self) -> &Value {
        &self.input
    }
    pub fn output(&self) -> &str {
        &self.output
    }
    /// `Ok`, `Refused` ou `Failed` : une trace ne voit pas le verdict, elle ne dit
    /// jamais `Proven`.
    pub fn fact(&self) -> StepFact {
        self.fact
    }
}

/// Apparie `Event::ToolUse` et `Event::ToolResult` en [`StepTrace`] masquées.
///
/// L'hôte le nourrit depuis sa sortie d'événements ; un résultat sans usage connu
/// (reprise, flux tronqué) ne donne rien.
#[derive(Default)]
pub struct TraceBuilder {
    pending: HashMap<String, (String, Value)>,
}

impl TraceBuilder {
    pub fn new() -> Self {
        Self::default()
    }

    /// Observe un événement ; rend une trace quand un résultat ferme un usage.
    pub fn observe(&mut self, event: &Event) -> Option<StepTrace> {
        match event {
            Event::ToolUse { id, tool, input } => {
                // Masqué dès l'entrée : même en attente, rien de brut n'est gardé.
                self.pending
                    .insert(id.clone(), (masquer(tool), masquer_valeur(input)));
                None
            }
            Event::ToolResult {
                id,
                text,
                refused,
                failed,
                ..
            } => {
                let (tool, input) = self.pending.remove(id)?;
                let fact = if *refused {
                    StepFact::Refused
                } else if *failed {
                    StepFact::Failed
                } else {
                    StepFact::Ok
                };
                Some(StepTrace::masked(&tool, &input, text, fact))
            }
            _ => None,
        }
    }
}

/// Le port du registre d'usage. Ce qui persiste passe par lui ; le crate n'écrit rien.
#[async_trait(?Send)]
pub trait UsageLedger {
    /// Ajoute les faits d'un run. `run_key` identifie le run de façon unique (session
    /// comprise) : un run déjà enregistré n'est pas recompté, et la méthode rend `false`.
    async fn record_run(&self, run_key: &str, facts: &[(String, StepFact)]) -> bool;

    /// Les compteurs des outils demandés qui en ont.
    async fn stats(&self, tools: &[String]) -> BTreeMap<String, LedgerStats>;

    /// Garde une trace d'appel (déjà masquée). Par défaut : rien n'est gardé.
    async fn record_trace(&self, _session: &str, _trace: &StepTrace) {}
}

/// Un registre en mémoire : la doublure de référence, et l'implémentation d'un hôte
/// qui ne persiste pas.
#[derive(Default)]
pub struct MemLedger {
    runs: RefCell<BTreeSet<String>>,
    stats: RefCell<BTreeMap<String, LedgerStats>>,
    traces: RefCell<Vec<(String, StepTrace)>>,
    clock: Cell<u64>,
}

impl MemLedger {
    pub fn new() -> Self {
        Self::default()
    }

    /// Les traces gardées, par session.
    pub fn traces(&self) -> Vec<(String, StepTrace)> {
        self.traces.borrow().clone()
    }
}

#[async_trait(?Send)]
impl UsageLedger for MemLedger {
    async fn record_run(&self, run_key: &str, facts: &[(String, StepFact)]) -> bool {
        if !self.runs.borrow_mut().insert(run_key.to_owned()) {
            return false;
        }
        let clock = self.clock.get().saturating_add(1);
        self.clock.set(clock);
        let mut stats = self.stats.borrow_mut();
        for (tool, fact) in facts {
            stats.entry(tool.clone()).or_default().add(*fact, clock);
        }
        true
    }

    async fn stats(&self, tools: &[String]) -> BTreeMap<String, LedgerStats> {
        let stats = self.stats.borrow();
        tools
            .iter()
            .filter_map(|tool| stats.get(tool).map(|s| (tool.clone(), *s)))
            .collect()
    }

    async fn record_trace(&self, session: &str, trace: &StepTrace) {
        self.traces
            .borrow_mut()
            .push((session.to_owned(), trace.clone()));
    }
}

/// Le [`Recorder`] qui nourrit un [`UsageLedger`] : un run, à son arrêt, sous la clé
/// `{session}:{run_id}` (les `run_id` du harnais recommencent à `run-1` à chaque session).
pub struct LedgerRecorder {
    ledger: Rc<dyn UsageLedger>,
    session: String,
}

impl LedgerRecorder {
    pub fn new(ledger: Rc<dyn UsageLedger>, session: impl Into<String>) -> Self {
        Self {
            ledger,
            session: session.into(),
        }
    }
}

#[async_trait(?Send)]
impl Recorder for LedgerRecorder {
    /// Rien au pas : son fait n'est connu qu'à l'arrêt (voir le module).
    async fn step(&self, _run_id: &str, _run: &Run, _step: &Step) {}

    async fn stopped(&self, run_id: &str, run: &Run, _stop: &Stop) {
        let key = format!("{}:{run_id}", self.session);
        self.ledger.record_run(&key, &run_facts(run)).await;
    }
}
