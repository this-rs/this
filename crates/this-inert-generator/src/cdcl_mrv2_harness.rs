//! Host-owned, in-process MRV2. Every authoritative verdict is issued by the Harnais.
//! The lab's whole route behind the same checker — matching, parity, then search by
//! lookahead — is [`crate::route`].
use crate::cdcl_mrv2::{self, Limits, Metrics, Witness as Raw};
use this_harness::constraint_proof::{Checked, Cnf, Witness, verify_witness};

#[derive(Debug)]
pub struct VerifiedSolve {
    pub verdict: Checked,
    pub metrics: Metrics,
}

/// A bounded local call, never a deployment permission or arbitrary input interface.
/// The separate verifier can safely abstain even if the solver finishes.
pub fn solve_verified(cnf: &Cnf, conflicts: u32) -> VerifiedSolve {
    let absent = |verdict| VerifiedSolve {
        verdict,
        metrics: Metrics::default(),
    };
    if conflicts > 100_000 {
        return absent(Checked::InvalidRequest);
    }
    let request = verify_witness(cnf, Witness::Unknown);
    if request != Checked::Unknown || conflicts == 0 {
        return absent(request);
    }
    let limits = Limits {
        conflicts: conflicts as usize,
        decisions: 150_000,
        propagations: 500_000,
        steps: 100_000_000,
        proof_literals: 750_000,
    };
    let a = match cdcl_mrv2::solve(cnf.vars, &cnf.clauses, limits) {
        Ok(a) => a,
        Err(cdcl_mrv2::Error::InvalidInput) => return absent(Checked::InvalidRequest),
        Err(cdcl_mrv2::Error::InternalInvariant) => return absent(Checked::Unknown),
    };
    let witness = match a.witness {
        Raw::Model(bits) => Witness::Model(bits),
        Raw::Rup(clauses) => Witness::RupAdditionsV1(clauses),
        Raw::Unknown => Witness::Unknown,
    };
    VerifiedSolve {
        verdict: verify_witness(cnf, witness),
        metrics: a.metrics,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn in_memory_results_checked_and_budgets_fail_closed() {
        let sat = Cnf {
            vars: 3,
            clauses: vec![vec![1, 2], vec![-1], vec![-2, 3]],
        };
        let unsat = Cnf {
            vars: 2,
            clauses: vec![vec![1, 2], vec![1, -2], vec![-1, 2], vec![-1, -2]],
        };
        assert_eq!(solve_verified(&sat, 10).verdict, Checked::Satisfiable);
        let x = solve_verified(&unsat, 10);
        assert_eq!(x.verdict, Checked::Unsatisfiable);
        assert!(x.metrics.conflicts > 0);
        assert_eq!(solve_verified(&unsat, 0).verdict, Checked::Unknown);
        assert_eq!(
            solve_verified(&unsat, 100_001).verdict,
            Checked::InvalidRequest
        );
        let malformed = Cnf {
            vars: 1,
            clauses: vec![vec![i32::MIN]],
        };
        assert_eq!(
            solve_verified(&malformed, 10).verdict,
            Checked::InvalidRequest
        );
    }
}
