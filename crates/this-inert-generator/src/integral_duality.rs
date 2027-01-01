//! Exact, bounded comparison of rank-two integral duality models.
//!
//! This is an independent certificate checker, not a curve or pairing
//! evaluator. It does not derive facts about geometry from a matrix, solve
//! for unknown points, or add facts to `resolve::Theory` on its own.

/// Rank-two integral matrix, in row-major order.
pub type Matrix = [[i128; 2]; 2];

const ID: Matrix = [[1, 0], [0, 1]];
/// Maximum number of declared action pairs checked by one call.
pub const MAX_ACTIONS: usize = 64;

/// An untrusted comparison of two integral models of the same dual.
/// All inverses are supplied as witnesses and checked in both orders.
/// The transport sends the first model to the second: y * transport = x.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Comparison {
    pub x: Matrix,
    pub x_inv: Matrix,
    pub y: Matrix,
    pub y_inv: Matrix,
    pub transport: Matrix,
    pub transport_inv: Matrix,
}

/// An independently verified exact input. Fields are private so callers
/// cannot fabricate a receipt. A receipt proves only the supplied matrices
/// and action pairs, not the mathematical interpretation assigned to them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VerifiedComparison {
    comparison: Comparison,
    actions: Vec<(Matrix, Matrix)>,
}

impl VerifiedComparison {
    /// Match the exact input, including every declared action in order.
    pub fn matches(&self, comparison: &Comparison, actions: &[(Matrix, Matrix)]) -> bool {
        &self.comparison == comparison && self.actions.as_slice() == actions
    }

    pub fn comparison(&self) -> &Comparison {
        &self.comparison
    }

    pub fn actions(&self) -> &[(Matrix, Matrix)] {
        &self.actions
    }
}

/// A refusal is not a mathematical disproof of a more general claim.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    BudgetExceeded,
    ArithmeticOverflow,
    InvalidInverse,
    IncompatibleForm,
    IncompatibleAction,
}

fn product(a: Matrix, b: Matrix) -> Result<Matrix, Refusal> {
    let mut c = [[0_i128; 2]; 2];
    for (i, row) in c.iter_mut().enumerate() {
        for (j, out) in row.iter_mut().enumerate() {
            let u = a[i][0]
                .checked_mul(b[0][j])
                .ok_or(Refusal::ArithmeticOverflow)?;
            let v = a[i][1]
                .checked_mul(b[1][j])
                .ok_or(Refusal::ArithmeticOverflow)?;
            *out = u.checked_add(v).ok_or(Refusal::ArithmeticOverflow)?;
        }
    }
    Ok(c)
}

fn inverse_against(a: Matrix, inv: Matrix) -> Result<(), Refusal> {
    if product(a, inv)? != ID || product(inv, a)? != ID {
        return Err(Refusal::InvalidInverse);
    }
    Ok(())
}

/// Check the supplied inverse witnesses, preservation of the two duality
/// forms, and commutation with every supplied pair of actions (ax, ay).
/// The empty action list makes no claim of naturality. Work is bounded by
/// MAX_ACTIONS and fixed-size checked integer products; no search is done.
pub fn verify(
    comparison: &Comparison,
    actions: &[(Matrix, Matrix)],
) -> Result<VerifiedComparison, Refusal> {
    if actions.len() > MAX_ACTIONS {
        return Err(Refusal::BudgetExceeded);
    }
    let w = *comparison;
    inverse_against(w.x, w.x_inv)?;
    inverse_against(w.y, w.y_inv)?;
    inverse_against(w.transport, w.transport_inv)?;
    if product(w.y, w.transport)? != w.x {
        return Err(Refusal::IncompatibleForm);
    }
    for &(ax, ay) in actions {
        if product(w.transport, ax)? != product(ay, w.transport)? {
            return Err(Refusal::IncompatibleAction);
        }
    }
    Ok(VerifiedComparison {
        comparison: w,
        actions: actions.to_vec(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn example() -> Comparison {
        Comparison {
            x: ID,
            x_inv: ID,
            y: [[1, 1], [0, 1]],
            y_inv: [[1, -1], [0, 1]],
            transport: [[1, -1], [0, 1]],
            transport_inv: [[1, 1], [0, 1]],
        }
    }

    #[test]
    fn exact_dual_comparison() {
        let w = example();
        let receipt = verify(&w, &[]).unwrap();
        assert!(receipt.matches(&w, &[]));
        assert_eq!(receipt.comparison(), &w);
        assert!(receipt.actions().is_empty());
    }

    #[test]
    fn naturality_and_exact_receipt() {
        let w = example();
        let ax = [[1, 0], [1, 1]];
        // Independent, hand-computed conjugate of ax.
        let ay = [[0, -1], [1, 2]];
        let receipt = verify(&w, &[(ax, ay)]).unwrap();
        assert!(receipt.matches(&w, &[(ax, ay)]));
        assert!(!receipt.matches(&w, &[]));
        assert!(!receipt.matches(&w, &[(ax, ID)]));
        assert_eq!(verify(&w, &[(ax, ID)]), Err(Refusal::IncompatibleAction));
    }

    #[test]
    fn forged_inverse() {
        let mut w = example();
        w.x_inv = [[1, 1], [0, 1]];
        assert_eq!(verify(&w, &[]), Err(Refusal::InvalidInverse));
    }

    #[test]
    fn singular_form() {
        let mut w = example();
        w.y = [[1, 0], [0, 0]];
        assert_eq!(verify(&w, &[]), Err(Refusal::InvalidInverse));
    }

    #[test]
    fn wrong_transport_with_valid_inverse() {
        let w = example();
        let bad = Comparison {
            transport: ID,
            transport_inv: ID,
            ..w
        };
        let receipt = verify(&w, &[]).unwrap();
        assert!(!receipt.matches(&bad, &[]));
        assert_eq!(verify(&bad, &[]), Err(Refusal::IncompatibleForm));
    }

    #[test]
    fn overflow_refused() {
        let mut w = example();
        w.x = [[i128::MAX, 0], [0, 1]];
        w.x_inv = [[2, 0], [0, 1]];
        assert_eq!(verify(&w, &[]), Err(Refusal::ArithmeticOverflow));
    }

    #[test]
    fn bounded_actions() {
        let w = example();
        let actions = vec![(ID, ID); MAX_ACTIONS];
        assert!(verify(&w, &actions).unwrap().matches(&w, &actions));
        let too_many = vec![(ID, ID); MAX_ACTIONS + 1];
        assert_eq!(verify(&w, &too_many), Err(Refusal::BudgetExceeded));
    }

    // Independent small-matrix oracle: adjugate/determinant over small
    // integers, followed by action on the two basis vectors.
    fn oracle_inv(a: Matrix) -> Option<Matrix> {
        let d = a[0][0] * a[1][1] - a[0][1] * a[1][0];
        if d.abs() != 1 {
            return None;
        }
        Some([[d * a[1][1], -d * a[0][1]], [-d * a[1][0], d * a[0][0]]])
    }

    fn oracle_apply(a: Matrix, b: [i128; 2]) -> [i128; 2] {
        [
            a[0][0] * b[0] + a[0][1] * b[1],
            a[1][0] * b[0] + a[1][1] * b[1],
        ]
    }

    #[test]
    fn exhaustive_small_integral_models() {
        let mut bases = Vec::new();
        for a in -1..=1 {
            for b in -1..=1 {
                for c in -1..=1 {
                    for d in -1..=1 {
                        let m = [[a, b], [c, d]];
                        if let Some(inv) = oracle_inv(m) {
                            bases.push((m, inv));
                        }
                    }
                }
            }
        }
        let mut count = 0;
        for &(x, x_inv) in &bases {
            for &(y, y_inv) in &bases {
                let p = oracle_apply(y_inv, [x[0][0], x[1][0]]);
                let q = oracle_apply(y_inv, [x[0][1], x[1][1]]);
                let t = [[p[0], q[0]], [p[1], q[1]]];
                let w = Comparison {
                    x,
                    x_inv,
                    y,
                    y_inv,
                    transport: t,
                    transport_inv: oracle_inv(t).unwrap(),
                };
                assert!(verify(&w, &[]).unwrap().matches(&w, &[]));
                let bad = Comparison {
                    transport: ID,
                    transport_inv: ID,
                    ..w
                };
                assert_eq!(verify(&bad, &[]).is_ok(), x == y);
                count += 1;
            }
        }
        assert_eq!((bases.len(), count), (40, 1600));
    }
}
