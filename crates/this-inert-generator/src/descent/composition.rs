//! Finite typed compositions. See docs/composition-fractale.md for the model.
//!
//! A plan is a feasible assignment. Only a separate proof over **all**
//! assignments can establish its projected answer. No tool is run here.
mod assembly;
mod greedy;
mod model;
mod packing;
mod proof;
mod search;

use crate::resolve::{Answer, graph::Standing};
pub use assembly::Composition;
pub use greedy::Greedy;
pub use packing::Packing;
use std::collections::BTreeMap;
use std::sync::Arc;
use this_descriptor::module::UsageDesc;

/// Zero-based (part, alternative) in this immutable version of the problem.
pub type Pick = (usize, usize);

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Variant {
    pub tool: String,
    /// Semantic output. Different tools may implement the same value.
    pub value: String,
    pub cost: u32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Port {
    pub part: usize,
    /// Expected type, including the unit where relevant.
    pub kind: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Part {
    pub id: String,
    pub revision: u64,
    pub scale: u32,
    /// Common output type of every alternative.
    pub kind: String,
    /// Argument name to producer. Each producer exposes a field named value.
    pub inputs: BTreeMap<String, Port>,
    pub options: Vec<Variant>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Observation {
    pub id: String,
    pub revision: u64,
    /// Known eliminates each listed option. Assumed adds a penalty to each.
    pub standing: Standing,
    pub rejects: Vec<Pick>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Probe {
    pub id: String,
    pub cost: u32,
    /// Predicted observation for each distinct value of the target.
    pub outcomes: BTreeMap<String, String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Problem {
    pub id: String,
    pub revision: u64,
    pub parts: Vec<Part>,
    /// No complete assignment may contain any one of these tuples in full.
    pub forbidden: Vec<Vec<Pick>>,
    pub observations: Vec<Observation>,
    pub target: usize,
    pub probes: Vec<Probe>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Conclusion {
    Certain(String),
    Ambiguous {
        values: Vec<String>,
        next: Option<String>,
    },
    Impossible,
    Unknown,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Plan {
    /// Option index per part, in input order.
    pub selected: Vec<usize>,
    pub cost: u64,
    pub lower_bound: u64,
    pub optimal: bool,
    /// Topological order, with shared producers represented once.
    pub order: Vec<usize>,
    pub usages: Vec<UsageDesc>,
    /// Optional arithmetic certificate when it strengthens the native bound.
    pub packing: Option<Packing>,
}

/// Policies share the same exact descent and independent projection proof.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Strategy {
    /// The original adaptive proposal followed by descent.
    #[default]
    Adaptive,
    /// Native descent with its ordinary fill, without an extra proposal.
    Exact,
    /// Let overlapping local proposals cooperate before exact descent.
    Cooperative,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Work {
    /// Number of independent groups, including cache hits.
    pub components: usize,
    pub reused: usize,
    /// Charged lookahead, debited from the same allowance as search_steps.
    pub greedy_steps: u64,
    /// Coordination is included in greedy_steps, never charged twice.
    pub coordination_steps: u64,
    /// Candidate unions visited and joint improvements committed.
    pub coalitions: u64,
    pub improvements: u64,
    /// Lookahead options tried, including failed trials.
    pub greedy_trials: u64,
    pub search_steps: u64,
    /// Native CDCL decisions including the optimality proof search.
    pub search_decisions: u64,
    pub proof_steps: u64,
    /// Decisions debited by Theory for the separate projection proof.
    pub proof_decisions: u64,
    /// Charged replay and checking allowance across both phases.
    pub checks: u64,
    /// Included in checks, spent only after all native optimization calls.
    pub bound_checks: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Report {
    pub conclusion: Conclusion,
    pub plan: Option<Plan>,
    pub work: Work,
    proof: Option<Answer>,
    snapshot: Arc<Problem>,
    allowance: u64,
    strategy: Strategy,
}

/// In-memory, single-owner cache. Old receipts own their versions independently.
/// Changing a producer invalidates its consumers and their coupled neighbors.
#[derive(Default)]
pub struct Session {
    cache: search::Cache,
}

impl Session {
    /// Reserve half the steps for greedy proposals and CDCL optimization, the rest for
    /// global evidence. Replay checks have an equal, separately split limit.
    /// Construction, source validation and the native initial fill are
    /// structurally bounded, outside the counters. Zero skips both phases.
    /// No assignment is promoted to a logical fact by its cost or popularity.
    pub fn solve(&mut self, problem: &Problem, steps: u64) -> Result<Report, String> {
        self.solve_with(problem, steps, Strategy::Adaptive)
    }

    /// Only the plan proposal policy changes. Switching policies does not
    /// invalidate certified optima of identical subproblems.
    pub fn solve_with(
        &mut self,
        problem: &Problem,
        steps: u64,
        strategy: Strategy,
    ) -> Result<Report, String> {
        let order = problem.order()?;
        let mut work = Work::default();
        let snapshot = Arc::new(problem.clone());
        if steps == 0 {
            return Ok(Report {
                conclusion: Conclusion::Unknown,
                plan: None,
                proof: None,
                allowance: 0,
                strategy,
                work,
                snapshot,
            });
        }
        let remaining = steps - steps / 2;
        let (conclusion, proof) = proof::prove(problem, remaining, remaining, &mut work)?;
        let plan = self
            .cache
            .optimize(problem, order, steps / 2, strategy, &mut work)?;
        self.cache.previous = Some(Arc::clone(&snapshot));
        if let Some(plan) = &plan {
            let i = problem.target;
            let value = &problem.parts[i].options[plan.selected[i]].value;
            let consistent = match &conclusion {
                Conclusion::Impossible => false,
                Conclusion::Certain(answer) => value == answer,
                Conclusion::Ambiguous { values, .. } => values.contains(value),
                Conclusion::Unknown => true,
            };
            if !consistent {
                return Err("plan contradicts the projected proof".into());
            }
        }
        Ok(Report {
            conclusion,
            plan,
            work,
            proof: Some(proof),
            allowance: steps,
            strategy,
            snapshot,
        })
    }
}

impl Report {
    pub fn strategy(&self) -> Strategy {
        self.strategy
    }

    /// The complete input read by this proof, including alternative domains.
    pub fn snapshot(&self) -> &Problem {
        &self.snapshot
    }

    /// The original, immutable global answer. It can include unsettled reasons.
    pub fn proof(&self) -> Option<&Answer> {
        self.proof.as_ref()
    }

    /// The original total step limit, also used to bound replay checks.
    pub fn allowance(&self) -> u64 {
        self.allowance
    }

    /// Native grounds and checker receipts with their original positional IDs.
    /// This is a view. Call verify to check the plan and conclusion.
    pub fn evidence(&self) -> Result<Option<serde_json::Value>, String> {
        let Some(answer) = &self.proof else {
            return Ok(None);
        };
        let t = proof::theory(&self.snapshot)?;
        if !answer.matches_theory(&t) {
            return Err("foreign proof".into());
        }
        Ok(Some(answer.json(&t)))
    }

    /// Recheck the proof under its original limits, then verify the plan
    /// from scratch. Extra replay credit can replace work inherited from
    /// earlier versions. A stronger cold bound covers a weaker claimed one.
    /// No amount of extra credit may change the archived logical verdict.
    /// Work counters describe the original call and are not authenticated.
    pub fn verify(&self, current: &Problem, steps: u64) -> bool {
        if current != self.snapshot() || steps < self.allowance {
            return false;
        }
        if self.allowance == 0 {
            return self.proof.is_none()
                && self.plan.is_none()
                && self.conclusion == Conclusion::Unknown;
        }
        let proof_limit = self.allowance - self.allowance / 2;
        let mut work = Work::default();
        let Ok((conclusion, proof)) = proof::prove(current, proof_limit, proof_limit, &mut work)
        else {
            return false;
        };
        if self.conclusion != conclusion || self.proof.as_ref() != Some(&proof) {
            return false;
        }
        let Some(plan) = &self.plan else {
            // No witness, cost or bound is claimed.
            return true;
        };
        let Ok(order) = current.order() else {
            return false;
        };
        if plan.order != order
            || current.read_cost(&plan.selected) != Some(plan.cost)
            || current.wire(&plan.selected, &order).as_ref() != Ok(&plan.usages)
            || plan.lower_bound > plan.cost
            || plan.optimal != (plan.lower_bound == plan.cost)
        {
            return false;
        }
        if let Some(packing) = &plan.packing {
            return self.strategy == Strategy::Cooperative
                && packing.proves_within(current, plan.lower_bound, steps - proof_limit);
        }
        search::Cache::default()
            .optimize(
                current,
                order,
                steps - proof_limit,
                self.strategy,
                &mut work,
            )
            .is_ok_and(|cold| cold.is_some_and(|v| v.lower_bound >= plan.lower_bound))
    }
}
