//! Finite typed compositions. See docs/composition-fractale.md for the model.
//!
//! A plan is a feasible assignment. Only a separate proof over **all**
//! assignments can establish its projected answer. No tool is run here.
mod model;
mod proof;
mod search;

use crate::resolve::{Answer, graph::Standing};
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
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Work {
    pub components: usize,
    pub reused: usize,
    pub search_steps: u64,
    pub proof_steps: u64,
    pub checks: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Report {
    pub conclusion: Conclusion,
    pub plan: Option<Plan>,
    pub work: Work,
    pub proof: Option<Answer>,
    snapshot: Arc<Problem>,
}

/// In-memory, single-owner cache. Old receipts own their versions independently.
/// Changing a producer invalidates its consumers and their coupled neighbors.
#[derive(Default)]
pub struct Session {
    cache: search::Cache,
}

impl Session {
    /// Reserve half of the CDCL steps for optimization, the remainder for
    /// global evidence. Native replay checks have their own allowance.
    /// No assignment is promoted to a logical fact by its cost or popularity.
    pub fn solve(&mut self, problem: &Problem, steps: u64) -> Result<Report, String> {
        let order = problem.order()?;
        let mut work = Work::default();
        let snapshot = Arc::new(problem.clone());
        if steps == 0 {
            return Ok(Report {
                conclusion: Conclusion::Unknown,
                plan: None,
                proof: None,
                work,
                snapshot,
            });
        }
        let remaining = steps - steps / 2;
        let (conclusion, proof) = proof::prove(problem, remaining, remaining, &mut work)?;
        let plan = self.cache.optimize(problem, order, steps / 2, &mut work)?;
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
            snapshot,
        })
    }
}

impl Report {
    /// The complete input read by this proof, including alternative domains.
    pub fn snapshot(&self) -> &Problem {
        &self.snapshot
    }

    /// Native grounds and checker receipts with their original positional IDs.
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

    /// Verify by a cold solve. A smaller replay allowance, or a cache hit
    /// that cannot be reproduced within it, can fail closed. Work counters
    /// describe the original call and are not claims about the replay.
    pub fn verify(&self, current: &Problem, steps: u64) -> bool {
        if current != self.snapshot() {
            return false;
        }
        Session::default().solve(current, steps).is_ok_and(|fresh| {
            fresh.conclusion == self.conclusion
                && fresh.plan == self.plan
                && fresh.proof == self.proof
        })
    }
}
