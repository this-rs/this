//! # Le registre d'usage des outils (`UsageLedger`)
//!
//! Ce que les outils ont **fait**, compté par run : pas ce qu'ils ont **dit**. Un outil qui
//! rend « ok » donne un [`StepFact::Ok`]. Un pas n'est [`StepFact::Proven`], seul compté dans
//! [`LedgerStats::attested_ok`], que s'il est **lui-même** une preuve
//! ([`this_agent::evidence::is_proof_with`], avec les déclarations de l'hôte) **et** que son
//! run a le verdict [`Verdict::Proven`]. Une lecture, une écriture sans effet ou sans
//! empreinte restent `Ok` : le succès d'un voisin ne les atteste pas. `Stop::Done` seul
//! n'atteste rien.
//!
//! ## D'où viennent les faits
//!
//! Du port [`Recorder`] : [`LedgerRecorder`] classe les pas à l'**arrêt** du run
//! ([`Recorder::stopped`]), sur le run final. C'est voulu : un outil abandonné ou un
//! travail lancé (`Outcome::deferred`) n'est marqué « effet inconnu » qu'après l'appel à
//! [`Recorder::step`], et le verdict n'existe qu'à l'arrêt. Les appels internes d'`execute`
//! passent par la même boucle et sont donc dans `run.steps` : chacun est compté une fois,
//! `execute` lui-même ne l'est pas (c'est un véhicule, pas une capacité). Un appel refusé
//! parce que son nom n'est pas dans les outils offerts (nom inventé par le modèle) n'est pas
//! compté : ce n'est pas un outil.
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
//! arguments et sa sortie restent des données NON fiables. Les noms d'outils des faits sont
//! masqués de même ([`run_facts`]).
//!
//! ## Les bornes
//!
//! Rien ne croît sans fin en mémoire ; au plafond, le plus ancien part :
//! [`TRACE_PENDING`] usages en attente dans un [`TraceBuilder`] ; [`MEM_LEDGER_RUNS`] clés
//! de run (au-delà, un run évincé qui serait réannoncé serait recompté),
//! [`MEM_LEDGER_TRACES`] traces et [`MEM_LEDGER_TOOLS`] outils comptés (le moins récemment
//! utilisé part) dans un [`MemLedger`].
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
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::rc::Rc;

use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use this_agent::evidence::{Verdict, is_proof_with};
use this_agent::masque::{masquer, masquer_valeur};
use this_agent::{Run, Step, Stop};

use crate::exec::toolbox::EXECUTE;
use crate::session::{LAUNCHED_END, LAUNCHED_START, UNKNOWN_TOOL_MOTIF};
use crate::{Event, Recorder, ToolStats};

/// Ce qu'un pas a établi, lu sur le run final.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StepFact {
    /// L'outil a répondu sans refus ni échec ; rien ne le prouve.
    Ok,
    /// Pas qui est lui-même une preuve, dans un run au verdict [`Verdict::Proven`] : la
    /// seule réussite attestée.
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
    } else if verdict == Verdict::Proven && is_proof_with(step, &run.declarations) {
        StepFact::Proven
    } else {
        StepFact::Ok
    }
}

/// Les faits d'un run, dans l'ordre des pas, `execute` et les noms inventés exclus, noms
/// d'outils masqués.
///
/// Le verdict est celui de [`Run::verdict`] : il exige `Stop::Done` et une écriture
/// réussie dont l'état observé a changé. Un run non terminé n'a aucun pas `Proven`.
pub fn run_facts(run: &Run) -> Vec<(String, StepFact)> {
    let verdict = run.verdict();
    run.steps
        .iter()
        .filter(|step| step.tool != EXECUTE && !invented(step))
        .map(|step| (masquer(&step.tool), step_fact(run, verdict, step)))
        .collect()
}

/// Un appel refusé parce que son nom n'est pas dans les outils offerts à ce tour.
fn invented(step: &Step) -> bool {
    step.refused
        && step
            .motif
            .as_deref()
            .is_some_and(|motif| motif.starts_with(UNKNOWN_TOOL_MOTIF))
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
    /// `Ok`, `Refused`, `Failed` ou `Unknown` (travail lancé) : une trace ne voit pas le
    /// verdict, elle ne dit jamais `Proven`.
    pub fn fact(&self) -> StepFact {
        self.fact
    }
}

/// Les usages en attente de leur résultat qu'un [`TraceBuilder`] garde au plus.
pub const TRACE_PENDING: usize = 256;
/// Les clés de run qu'un [`MemLedger`] retient au plus pour ne pas recompter.
pub const MEM_LEDGER_RUNS: usize = 4096;
/// Les traces qu'un [`MemLedger`] garde au plus.
pub const MEM_LEDGER_TRACES: usize = 1024;
/// Les outils qu'un [`MemLedger`] compte au plus.
pub const MEM_LEDGER_TOOLS: usize = 1024;

/// Apparie `Event::ToolUse` et `Event::ToolResult` en [`StepTrace`] masquées.
///
/// L'hôte le nourrit depuis sa sortie d'événements ; un résultat sans usage connu
/// (reprise, flux tronqué, ou usage évincé au-delà de [`TRACE_PENDING`]) ne donne rien.
#[derive(Default)]
pub struct TraceBuilder {
    /// `(id, outil, arguments)`, du plus ancien au plus récent.
    pending: VecDeque<(String, String, Value)>,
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
                self.pending.retain(|(pending, ..)| pending != id);
                if self.pending.len() >= TRACE_PENDING {
                    self.pending.pop_front();
                }
                self.pending
                    .push_back((id.clone(), masquer(tool), masquer_valeur(input)));
                None
            }
            Event::ToolResult {
                id,
                text,
                refused,
                failed,
                ..
            } => {
                let at = self
                    .pending
                    .iter()
                    .position(|(pending, ..)| pending == id)?;
                let (_, tool, input) = self.pending.remove(at)?;
                let fact = if *refused {
                    StepFact::Refused
                } else if *failed {
                    StepFact::Failed
                } else if launched(text) {
                    StepFact::Unknown
                } else {
                    StepFact::Ok
                };
                Some(StepTrace::masked(&tool, &input, text, fact))
            }
            _ => None,
        }
    }
}

/// Le résultat porte la mention que le harnais ajoute à un travail lancé
/// (`Outcome::deferred`) : l'événement n'a pas d'autre champ pour le dire. Un outil qui
/// l'imiterait ne ferait que rendre sa propre trace `Unknown`.
fn launched(text: &str) -> bool {
    text.ends_with(LAUNCHED_END) && text.contains(LAUNCHED_START)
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
/// qui ne persiste pas. Borné : voir « Les bornes » dans le module.
#[derive(Default)]
pub struct MemLedger {
    /// Les clés connues, et leur ordre d'arrivée pour l'éviction.
    runs: RefCell<(BTreeSet<String>, VecDeque<String>)>,
    stats: RefCell<BTreeMap<String, LedgerStats>>,
    traces: RefCell<VecDeque<(String, StepTrace)>>,
    clock: Cell<u64>,
}

impl MemLedger {
    pub fn new() -> Self {
        Self::default()
    }

    /// Les traces gardées, par session.
    pub fn traces(&self) -> Vec<(String, StepTrace)> {
        self.traces.borrow().iter().cloned().collect()
    }
}

#[async_trait(?Send)]
impl UsageLedger for MemLedger {
    async fn record_run(&self, run_key: &str, facts: &[(String, StepFact)]) -> bool {
        {
            let (known, order) = &mut *self.runs.borrow_mut();
            if !known.insert(run_key.to_owned()) {
                return false;
            }
            order.push_back(run_key.to_owned());
            if order.len() > MEM_LEDGER_RUNS
                && let Some(oldest) = order.pop_front()
            {
                known.remove(&oldest);
            }
        }
        let clock = self.clock.get().saturating_add(1);
        self.clock.set(clock);
        let mut stats = self.stats.borrow_mut();
        for (tool, fact) in facts {
            stats.entry(tool.clone()).or_default().add(*fact, clock);
        }
        while stats.len() > MEM_LEDGER_TOOLS {
            let oldest = stats
                .iter()
                .min_by_key(|(_, s)| s.stats.last_used)
                .map(|(tool, _)| tool.clone());
            let Some(oldest) = oldest else { break };
            stats.remove(&oldest);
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
        let mut traces = self.traces.borrow_mut();
        if traces.len() >= MEM_LEDGER_TRACES {
            traces.pop_front();
        }
        traces.push_back((session.to_owned(), trace.clone()));
    }
}

/// Le [`Recorder`] qui nourrit un [`UsageLedger`] : un run, à son arrêt, sous la clé
/// `{session}:{incarnation}:{run_id}`.
///
/// Les `run_id` du harnais recommencent à `run-1` à chaque nouveau [`crate::Harness`]
/// (redémarrage, restauration d'un snapshot), et le registre, lui, dure : `incarnation`
/// les distingue. Sans elle, les runs d'une session reprise seraient pris pour déjà
/// comptés et perdus en silence.
pub struct LedgerRecorder {
    ledger: Rc<dyn UsageLedger>,
    session: String,
    incarnation: String,
}

impl LedgerRecorder {
    /// `incarnation` est un nonce **neuf pour chaque harnais** que l'hôte monte (le crate ne
    /// fait aucune I/O et ne peut pas le persister) : en natif,
    /// [`this_agent::untrusted::fresh_nonce`] convient ; en wasm32, où il se répète d'un
    /// chargement à l'autre, l'hôte tire le sien (`crypto.getRandomValues`, par exemple).
    /// Un recorder sert un seul harnais.
    pub fn new(
        ledger: Rc<dyn UsageLedger>,
        session: impl Into<String>,
        incarnation: impl Into<String>,
    ) -> Self {
        Self {
            ledger,
            session: session.into(),
            incarnation: incarnation.into(),
        }
    }
}

#[async_trait(?Send)]
impl Recorder for LedgerRecorder {
    /// Rien au pas : son fait n'est connu qu'à l'arrêt (voir le module).
    async fn step(&self, _run_id: &str, _run: &Run, _step: &Step) {}

    async fn stopped(&self, run_id: &str, run: &Run, _stop: &Stop) {
        let key = format!("{}:{}:{run_id}", self.session, self.incarnation);
        self.ledger.record_run(&key, &run_facts(run)).await;
    }
}
