//! Native proof boundary: a solver proposal is never a verified verdict.
//! The checker is deterministic, bounded, and independent of callers, tools, and transports.
use crate::{Declaration, Outcome, ToolCall, ToolSpec, Toolbox};
use async_trait::async_trait;
use serde_json::json;
const MAX_VARS: usize = 96;
const MAX_INPUT_CLAUSES: usize = 8_192;
const MAX_PROOF_CLAUSES: usize = 16_384;
const MAX_CONFLICTS: u32 = 100_000;
const VERIFY_CHECKS: u32 = 35_000_000;

#[derive(Clone, Debug)]
pub struct Cnf {
    pub vars: usize,
    pub clauses: Vec<Vec<i32>>,
}

#[derive(Clone, Debug)]
pub enum Witness {
    Model(Vec<bool>),
    /// Addition-only reverse-unit-propagation steps. Not general DRAT.
    RupAdditionsV1(Vec<Vec<i32>>),
    Unknown,
}

/// Host-supplied, bounded producer. Not an OS, repository or model capability.
pub trait Producer {
    fn propose(&self, cnf: &Cnf, conflicts: u32) -> Witness;
}

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub enum Checked {
    Satisfiable,
    Unsatisfiable,
    Unknown,
    InvalidRequest,
    InvalidWitness,
}

fn valid_cnf(cnf: &Cnf) -> bool {
    cnf.vars <= MAX_VARS
        && cnf.clauses.len() <= MAX_INPUT_CLAUSES
        && cnf.clauses.iter().all(|c| valid_clause(c, cnf.vars))
}

/// Check a solver proposal against the admitted constraints, without invoking a solver.
pub fn verify_witness(cnf: &Cnf, witness: Witness) -> Checked {
    if !valid_cnf(cnf) {
        return Checked::InvalidRequest;
    }
    verify_admitted_witness(cnf, witness)
}

/// Ask a producer only after validating the instance and its search budget.
pub fn check_trial(p: &impl Producer, cnf: &Cnf, conflicts: u32) -> Checked {
    if conflicts > MAX_CONFLICTS || !valid_cnf(cnf) {
        return Checked::InvalidRequest;
    }
    if conflicts == 0 {
        return Checked::Unknown;
    }
    verify_admitted_witness(cnf, p.propose(cnf, conflicts))
}

fn verify_admitted_witness(cnf: &Cnf, witness: Witness) -> Checked {
    match witness {
        Witness::Unknown => Checked::Unknown,
        Witness::Model(model) => {
            if model.len() == cnf.vars
                && cnf
                    .clauses
                    .iter()
                    .all(|c| c.iter().any(|&l| model[var(l) - 1] == (l > 0)))
            {
                Checked::Satisfiable
            } else {
                Checked::InvalidWitness
            }
        }
        Witness::RupAdditionsV1(proof) => rup(cnf, proof),
    }
}

fn var(l: i32) -> usize {
    l.unsigned_abs() as usize
}

fn valid_clause(c: &[i32], n: usize) -> bool {
    c.len() <= 2 * n && c.iter().all(|&l| (1..=n).contains(&var(l)))
}

fn canonical(mut c: Vec<i32>) -> Option<Vec<i32>> {
    c.sort_unstable();
    c.dedup();
    if c.iter().any(|l| c.binary_search(&-l).is_ok()) {
        None
    } else {
        Some(c)
    }
}

fn rup(cnf: &Cnf, proof: Vec<Vec<i32>>) -> Checked {
    rup_with_fuel(cnf, proof, VERIFY_CHECKS)
}

fn rup_with_fuel(cnf: &Cnf, proof: Vec<Vec<i32>>, mut fuel: u32) -> Checked {
    if proof.len() > MAX_PROOF_CLAUSES
        || !proof.last().is_some_and(Vec::is_empty)
        || !proof.iter().all(|c| valid_clause(c, cnf.vars))
    {
        return Checked::InvalidWitness;
    }
    let mut state = VerifyState::new(cnf.vars);
    for c in cnf.clauses.iter().cloned().filter_map(canonical) {
        state.add(c);
    }
    for c in proof {
        // The small CDCL producer emits no tautological learned clauses.
        let Some(c) = canonical(c) else {
            return Checked::InvalidWitness;
        };
        match state.conflict(&c, &mut fuel) {
            Some(true) => state.add(c),
            Some(false) => return Checked::InvalidWitness,
            None => return Checked::Unknown,
        }
    }
    Checked::Unsatisfiable
}

fn idx(x: i32) -> usize {
    2 * var(x) + usize::from(x < 0)
}
fn implied(l: i32, val: &mut [i8], q: &mut Vec<i32>) -> bool {
    let sign = if l > 0 { 1 } else { -1 };
    let slot = &mut val[var(l)];
    if *slot == 0 {
        *slot = sign;
        q.push(l);
    }
    *slot == sign
}
fn tick(fuel: &mut u32) -> Option<()> {
    *fuel = fuel.checked_sub(1)?;
    Some(())
}
struct VerifyState {
    clauses: Vec<Vec<i32>>,
    watches: Vec<Vec<usize>>,
    units: Vec<i32>,
    already_empty: bool,
    n: usize,
}

impl VerifyState {
    fn new(n: usize) -> Self {
        Self {
            clauses: vec![],
            watches: vec![vec![]; 2 * (n + 1)],
            units: vec![],
            already_empty: false,
            n,
        }
    }

    fn add(&mut self, c: Vec<i32>) {
        match c.len() {
            0 => self.already_empty = true,
            1 => self.units.push(c[0]),
            _ => {
                let key = self.clauses.len();
                self.watches[idx(c[0])].push(key);
                self.watches[idx(c[1])].push(key);
                self.clauses.push(c);
            }
        }
    }

    /// Independent checker: negate only the proposed clause. Retain the
    /// watcher positions, not assignments or any decisions, between steps.
    fn conflict(&mut self, lemma: &[i32], fuel: &mut u32) -> Option<bool> {
        tick(fuel)?;
        if self.already_empty {
            return Some(true);
        }
        let mut val = vec![0_i8; self.n + 1];
        let mut trail = vec![];
        for l in self.units.iter().copied().chain(lemma.iter().map(|l| -*l)) {
            tick(fuel)?;
            if !implied(l, &mut val, &mut trail) {
                return Some(true);
            }
        }
        let eval = |lit: i32, values: &[i8]| values[var(lit)] * if lit > 0 { 1 } else { -1 };
        let mut head = 0;
        while head < trail.len() {
            let false_lit = -trail[head];
            head += 1;
            tick(fuel)?;
            let watch = idx(false_lit);
            let mut k = 0;
            while k < self.watches[watch].len() {
                tick(fuel)?;
                let clause_id = self.watches[watch][k];
                let c = &mut self.clauses[clause_id];
                if c[0] == false_lit {
                    c.swap(0, 1);
                }
                debug_assert_eq!(c[1], false_lit);
                let other = c[0];
                if eval(other, &val) == 1 {
                    k += 1;
                    continue;
                }

                let mut new = None;
                for (i, &l) in c.iter().enumerate().skip(2) {
                    tick(fuel)?;
                    if eval(l, &val) >= 0 {
                        new = Some(i);
                        break;
                    }
                }
                if let Some(i) = new {
                    let replacement = idx(c[i]);
                    c.swap(1, i);
                    self.watches[watch].swap_remove(k);
                    self.watches[replacement].push(clause_id);
                } else {
                    if !implied(other, &mut val, &mut trail) {
                        return Some(true);
                    }
                    k += 1;
                }
            }
        }
        Some(false)
    }
}

/// Host-bound read-only adapter for this capability. Not registered automatically.
/// The real CDCL producer must be supplied by a trusted caller.
pub struct CnfTrialTool<P> {
    cnf: Cnf,
    conflicts: u32,
    producer: P,
}

impl<P: Producer> CnfTrialTool<P> {
    pub fn from_host(cnf: Cnf, conflicts: u32, producer: P) -> Self {
        Self {
            cnf,
            conflicts,
            producer,
        }
    }
}

#[async_trait(?Send)]
impl<P: Producer> Toolbox for CnfTrialTool<P> {
    fn specs(&self) -> Vec<ToolSpec> {
        vec![ToolSpec {
            name: "check_inert_cnf".into(),
            description: "Check the host-selected virtual CNF with independent witness validation"
                .into(),
            parameters: json!({"type":"object","additionalProperties":false}),
            parallel_safe: false,
        }]
    }

    fn declarations(&self) -> Vec<Declaration> {
        vec![Declaration::reads("check_inert_cnf")]
    }

    async fn call(&self, call: &ToolCall) -> Outcome {
        if call.name != "check_inert_cnf" || call.arguments != json!({}) {
            return Outcome::refused("Outside the host's CNF binding", "invalid_cnf_call");
        }
        match check_trial(&self.producer, &self.cnf, self.conflicts) {
            Checked::Satisfiable => Outcome::ok("SAT: assignment independently checked"),
            Checked::Unsatisfiable => {
                Outcome::ok("UNSAT: addition-only RUP proof independently checked")
            }
            Checked::Unknown => {
                Outcome::refused("Unknown: no proof within limits", "cnf_abstention")
            }
            Checked::InvalidRequest => {
                Outcome::refused("Invalid or oversized CNF request", "invalid_cnf_request")
            }
            Checked::InvalidWitness => {
                Outcome::refused("Witness failed verification", "invalid_cnf_witness")
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    struct Mock(Witness, Cell<u32>);
    impl Producer for Mock {
        fn propose(&self, _: &Cnf, conflicts: u32) -> Witness {
            self.1.set(conflicts);
            self.0.clone()
        }
    }

    fn witness(x: Witness) -> Mock {
        Mock(x, Cell::new(0))
    }

    fn impossible() -> Cnf {
        Cnf {
            vars: 2,
            clauses: vec![vec![1, 2], vec![1, -2], vec![-1, 2], vec![-1, -2]],
        }
    }

    #[test]
    fn rup_must_replay_against_exact_premises() {
        let c = impossible();
        let p = witness(Witness::RupAdditionsV1(vec![vec![1], vec![]]));
        assert_eq!(check_trial(&p, &c, 100), Checked::Unsatisfiable);
        let mut changed = c.clone();
        changed.clauses.pop();
        assert_eq!(check_trial(&p, &changed, 100), Checked::InvalidWitness);
    }

    #[test]
    fn bogus_empty_clause_and_missing_conclusion_refused() {
        let c = impossible();
        for proof in [vec![vec![]], vec![vec![1]], vec![]] {
            assert_eq!(
                check_trial(&witness(Witness::RupAdditionsV1(proof)), &c, 100),
                Checked::InvalidWitness
            );
        }
    }

    #[test]
    fn sat_assignment_checked_and_bound() {
        let mut c = impossible();
        let m = witness(Witness::Model(vec![true, true]));
        assert_eq!(check_trial(&m, &c, 100), Checked::InvalidWitness);
        c.clauses.pop();
        assert_eq!(check_trial(&m, &c, 100), Checked::Satisfiable);
        assert_eq!(
            check_trial(&witness(Witness::Model(vec![true])), &c, 100),
            Checked::InvalidWitness
        );
    }

    #[test]
    fn zero_or_invalid_budget_does_not_invoke_producer() {
        let c = impossible();
        let p = witness(Witness::Unknown);
        assert_eq!(check_trial(&p, &c, 0), Checked::Unknown);
        assert_eq!(
            check_trial(&p, &c, MAX_CONFLICTS + 1),
            Checked::InvalidRequest
        );
        assert_eq!(p.1.get(), 0);
        assert_eq!(check_trial(&p, &c, 11), Checked::Unknown);
        assert_eq!(p.1.get(), 11);
    }

    #[test]
    fn malformed_literals_rejected_before_backend() {
        let p = witness(Witness::Unknown);
        for l in [0, 3, i32::MIN] {
            assert_eq!(
                check_trial(
                    &p,
                    &Cnf {
                        vars: 2,
                        clauses: vec![vec![l]]
                    },
                    10
                ),
                Checked::InvalidRequest
            );
        }
        assert_eq!(p.1.get(), 0);
    }

    #[test]
    fn verifier_fuel_is_bounded_and_expires_as_unknown() {
        assert_eq!(VerifyState::new(1).conflict(&[], &mut 0), None);
        let c = Cnf {
            vars: 2,
            clauses: vec![vec![1, 2]; 8_192],
        };
        // Redundant duplicate additions are valid, but the verifier has finite fuel.
        let mut c = c;
        c.clauses[8_191] = vec![1];
        let mut p = vec![vec![1]; 8_000];
        p.push(vec![]);
        assert_eq!(rup_with_fuel(&c, p, 5_000_000), Checked::Unknown);
    }
}

#[cfg(test)]
mod direct_tests {
    use super::*;
    #[test]
    fn checks_without_an_adapter_or_producer() {
        let c = Cnf {
            vars: 2,
            clauses: vec![vec![1, 2], vec![-1]],
        };
        assert_eq!(
            verify_witness(&c, Witness::Model(vec![false, true])),
            Checked::Satisfiable
        );
        assert_eq!(
            verify_witness(&c, Witness::Model(vec![true, false])),
            Checked::InvalidWitness
        );
        assert_eq!(
            verify_witness(&c, Witness::RupAdditionsV1(vec![vec![]])),
            Checked::InvalidWitness
        );
        let mut d = c;
        d.clauses.push(vec![-2]);
        assert_eq!(
            verify_witness(&d, Witness::RupAdditionsV1(vec![vec![]])),
            Checked::Unsatisfiable
        );
        assert_eq!(verify_witness(&d, Witness::Unknown), Checked::Unknown);
        d.clauses.push(vec![i32::MIN]);
        assert_eq!(
            verify_witness(&d, Witness::Unknown),
            Checked::InvalidRequest
        );
    }
}
