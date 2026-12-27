//! Opt-in adapter for the inert scenario only. This is not a lab MG2 producer
//! or an adapter for external effects.
use super::{
    AtomicUnit, Candidate, CompactPlan, Outcome, Plan, Receipt, Spec, best_candidate,
    commit_compact_with, commit_with, fingerprint, generate, generate_compact, tick_observe,
};
pub fn digest(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}
use this_harness::pre_action::{Forecast, Measure, Observation, Refusal, Simulator};

pub struct PortSimulator {
    unit: AtomicUnit,
}

impl PortSimulator {
    pub fn new(revision: u64) -> Self {
        Self {
            unit: AtomicUnit {
                revision,
                receipts: vec![],
            },
        }
    }

    /// Predict without allocating an action for the journal. The result is
    /// identical to the forecast from [`Simulator::simulate`].
    pub fn forecast(&self, spec: &Spec) -> Result<Forecast, Refusal> {
        self.check_revision(spec)?;
        let candidate = best_candidate(spec)
            .map_err(|_| Refusal::InvalidScenario)?
            .ok_or(Refusal::NoAction)?;
        make_forecast(fingerprint(spec), &candidate)
    }

    fn check_revision(&self, spec: &Spec) -> Result<(), Refusal> {
        // Refuse before the journal reserves an action that can never be committed.
        if spec.revision != self.unit.revision || spec.revision == u64::MAX {
            return Err(Refusal::InvalidScenario);
        }
        Ok(())
    }

    /// Borrow the same simulator with a compact action. The journal and evidence
    /// formats are unchanged. The ordinary [`Simulator`] impl still returns a [`Plan`].
    pub fn compact(&mut self) -> impl Simulator<Scenario = Spec, Action = CompactPlan> + '_ {
        self.counted(|| {})
    }

    pub fn applied(&self) -> usize {
        self.unit.receipts.len()
    }
}

fn make_forecast(scenario: String, candidate: &Candidate) -> Result<Forecast, Refusal> {
    Ok(Forecast {
        scenario,
        action: digest(
            &serde_json::to_vec(&candidate.actions).map_err(|_| Refusal::InvalidScenario)?,
        ),
        measure: measures(&candidate.prediction),
    })
}

fn measures(outcome: &Outcome) -> Measure {
    Measure {
        utility: outcome.score.into(),
        completed: outcome.finished.len() as u32,
        ticks: outcome.makespan.into(),
    }
}

impl Simulator for PortSimulator {
    type Scenario = Spec;
    type Action = (Spec, Plan);

    fn simulate(&self, spec: &Spec) -> Result<(Self::Action, Forecast), Refusal> {
        self.check_revision(spec)?;
        let plan = generate(spec).map_err(|_| Refusal::InvalidScenario)?;
        let candidate = plan
            .selected
            .and_then(|i| plan.alternatives.get(i))
            .ok_or(Refusal::NoAction)?;
        let forecast = make_forecast(plan.before.clone(), candidate)?;
        Ok(((spec.clone(), plan), forecast))
    }

    fn apply_and_observe(&mut self, (spec, plan): Self::Action) -> Option<Observation> {
        let receipt = commit_with(&spec, &plan, &mut self.unit, tick_observe).ok()?;
        observation(receipt)
    }
}

fn observation(receipt: Receipt) -> Option<Observation> {
    Some(Observation {
        action: digest(&serde_json::to_vec(&receipt.selected.actions).ok()?),
        measure: measures(&receipt.observed),
        evidence: digest(&serde_json::to_vec(&receipt).ok()?),
    })
}

use async_trait::async_trait;
use serde_json::json;
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};
use this_harness::{
    Clock, Declaration, Outcome as ToolOutcome, ToolCall, ToolSpec, Toolbox,
    durable::RecoveryStore,
    persistent_wake::WakePermit,
    pre_action::{Error, ExperienceScope, Journal, Run},
};

// Publish each actual effect before the journal awaits its final write. That
// write may be cancelled, leaving the reservation Armed and no confirmed Run.
pub(crate) struct CountedPort<'a, F> {
    simulator: &'a mut PortSimulator,
    on_effect: F,
}

impl PortSimulator {
    pub(crate) fn counted<F: Fn()>(&mut self, on_effect: F) -> CountedPort<'_, F> {
        CountedPort {
            simulator: self,
            on_effect,
        }
    }
}

impl<F: Fn()> Simulator for CountedPort<'_, F> {
    type Scenario = Spec;
    type Action = CompactPlan;

    fn simulate(&self, spec: &Spec) -> Result<(Self::Action, Forecast), Refusal> {
        self.simulator.check_revision(spec)?;
        let plan = generate_compact(spec).map_err(|_| Refusal::InvalidScenario)?;
        let candidate = plan
            .selected()
            .and_then(|i| plan.candidate(i))
            .ok_or(Refusal::NoAction)?;
        let forecast = make_forecast(plan.before().to_owned(), &candidate)?;
        Ok((plan, forecast))
    }

    fn apply_and_observe(&mut self, plan: Self::Action) -> Option<Observation> {
        let receipt =
            commit_compact_with(plan.spec(), &plan, &mut self.simulator.unit, tick_observe).ok()?;
        (self.on_effect)();
        observation(receipt)
    }
}

/// A single, opt-in virtual trial bound by a trusted host to an authenticated
/// identity, one accepted wake, and one fixed inert Spec. The model cannot
/// select the input, underlying action, wake, scopes or persistence target.
/// Install this only on an isolated Harness; it is not a default tool.
pub struct PortTrialTool<S: RecoveryStore> {
    store: Rc<S>,
    scope: ExperienceScope,
    permit: WakePermit,
    clock: Rc<dyn Clock>,
    scenario: Spec,
    adapter: RefCell<Option<PortSimulator>>,
    result: RefCell<Option<Run>>,
    applied: Cell<usize>,
}

impl<S: RecoveryStore> PortTrialTool<S> {
    pub fn from_host(
        store: Rc<S>,
        scope: ExperienceScope,
        permit: WakePermit,
        clock: Rc<dyn Clock>,
        scenario: Spec,
    ) -> Option<Self> {
        if !scope.owns_wake(&permit) || permit.remaining_ms(clock.as_ref()).is_none() {
            return None;
        }
        let adapter = PortSimulator::new(scenario.revision);
        Some(Self {
            store,
            scope,
            permit,
            clock,
            scenario,
            adapter: RefCell::new(Some(adapter)),
            result: RefCell::new(None),
            applied: Cell::new(0),
        })
    }

    pub fn take_result(&self) -> Option<Run> {
        self.result.borrow_mut().take()
    }
    pub fn applied(&self) -> usize {
        self.applied.get()
    }
}

#[async_trait(?Send)]
impl<S: RecoveryStore> Toolbox for PortTrialTool<S> {
    fn specs(&self) -> Vec<ToolSpec> {
        vec![ToolSpec {
            name: "run_inert_trial".into(),
            description: "Opt-in virtual port simulation".into(),
            parameters: json!({"type":"object","additionalProperties":false}),
            parallel_safe: false,
        }]
    }

    fn declarations(&self) -> Vec<Declaration> {
        vec![Declaration::writes("run_inert_trial")]
    }

    async fn call(&self, call: &ToolCall) -> ToolOutcome {
        if call.name != "run_inert_trial" || call.arguments != json!({}) {
            return ToolOutcome::refused(
                "Outside the host's trial binding",
                "inert_trial_outside_host_binding",
            );
        }
        let allowed = || self.permit.remaining_ms(self.clock.as_ref()).is_some();
        if !allowed() {
            return ToolOutcome::refused("Host wake expired", "inert_trial_authority_expired");
        }
        let Some(mut adapter) = self.adapter.borrow_mut().take() else {
            return ToolOutcome::refused(
                "Trial already attempted",
                "inert_trial_already_attempted",
            );
        };
        let mut counted = adapter.counted(|| self.applied.set(self.applied.get() + 1));
        let result = Journal::from_host(self.store.as_ref(), &self.scope)
            .run_guarded(self.permit.dedup(), &mut counted, &self.scenario, allowed)
            .await;
        match result {
            Ok(run) => {
                let refused = matches!(run, Run::Rejected(_));
                self.result.replace(Some(run));
                if refused {
                    ToolOutcome::refused("No simulated action admitted", "inert_trial_no_action")
                } else {
                    ToolOutcome::ok("Inert observation qualified")
                }
            }
            Err(Error::AuthorityExpired) => {
                ToolOutcome::refused("Host wake expired", "inert_trial_authority_expired")
            }
            Err(_) => ToolOutcome::refused("No experience confirmed", "inert_trial_not_confirmed"),
        }
    }
}

/// Optional, pure tool. The host chooses the claim; the model cannot supply
/// a certificate, choose a persistence target, or act outside this computation.
pub struct SymbolicTrialTool {
    claim: crate::symbolic::Claim,
}

impl SymbolicTrialTool {
    pub fn from_host(claim: crate::symbolic::Claim) -> Self {
        Self { claim }
    }
}

#[async_trait(?Send)]
impl Toolbox for SymbolicTrialTool {
    fn specs(&self) -> Vec<ToolSpec> {
        vec![ToolSpec {
            name: "check_symbolic_claim".into(),
            description: "Generate a checked certificate for the host-selected claim".into(),
            parameters: json!({"type":"object","additionalProperties":false}),
            parallel_safe: true,
        }]
    }

    fn declarations(&self) -> Vec<Declaration> {
        vec![Declaration::reads("check_symbolic_claim")]
    }

    async fn call(&self, call: &ToolCall) -> ToolOutcome {
        if call.name != "check_symbolic_claim" || call.arguments != json!({}) {
            return ToolOutcome::refused(
                "Outside the host's claim binding",
                "invalid_symbolic_call",
            );
        }
        let Some(receipt) = crate::symbolic::MathReceipt::generate(self.claim) else {
            return ToolOutcome::refused("No checked certificate", "symbolic_abstention");
        };
        match serde_json::to_string(&receipt) {
            Ok(json) => ToolOutcome::ok(json),
            Err(_) => ToolOutcome::refused("Certificate encoding failed", "symbolic_encoding"),
        }
    }
}
