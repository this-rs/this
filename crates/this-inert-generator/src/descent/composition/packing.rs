//! A direct cost certificate on the original forbidden tuples. Does not
//! propose an assignment, propagate a choice or branch.
use super::{Pick, Problem, search::Index};
use std::collections::BTreeSet;

/// Sum of independent minima and charges on excluded combinations of
/// minimizing picks. Any feasible assignment must break every charged row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Packing {
    pub minimum: u64,
    pub charges: Vec<(Vec<Pick>, u64)>,
}

impl Packing {
    /// Check the inequality independently of the order that produced it.
    /// All claims at one part must concern the same minimizing option.
    /// Every other option must pay at least their sum above the minimum.
    pub fn proves(&self, problem: &Problem, lower: u64) -> bool {
        self.proves_within(problem, lower, u64::MAX)
    }

    fn allowance(index: &Index<'_>) -> u64 {
        let prices: usize = (0..index.excluded.len())
            .map(|i| index.costs(i).len())
            .sum();
        let arity: usize = index.excluded.iter().flatten().map(|r| r.len()).sum();
        (prices + 3 * arity) as u64
    }

    pub(super) fn proves_within(&self, problem: &Problem, lower: u64, checks: u64) -> bool {
        if problem.validate().is_err() || self.charges.len() > problem.parts.len() {
            return false;
        }
        let index = Index::compile(problem);
        if checks < Self::allowance(&index) {
            return false;
        }
        let mut rows: BTreeSet<_> = index.excluded.iter().flatten().copied().collect();
        let mut charged = vec![None; problem.parts.len()];
        let mut total = self.minimum;
        for (row, price) in &self.charges {
            if *price == 0 || !rows.remove(row.as_slice()) {
                return false;
            }
            let Some(sum) = total.checked_add(*price) else {
                return false;
            };
            total = sum;
            for &(i, j) in row {
                let (option, owed) = charged[i].get_or_insert((j, 0u64));
                if *option != j {
                    return false;
                }
                // Owed is a subsum of total, with at most one term per row.
                *owed += price;
            }
        }
        let mut base = 0;
        for (i, claim) in charged.into_iter().enumerate() {
            let costs = index.costs(i);
            let min = *costs.iter().min().expect("validated domain");
            base += min as u64;
            if let Some((j, owed)) = claim {
                if costs[j] != min
                    || costs
                        .iter()
                        .enumerate()
                        .any(|(k, &price)| k != j && ((price - min) as u64) < owed)
                {
                    return false;
                }
            }
        }
        base == self.minimum && total == lower
    }

    /// Check the gap left by descent in a single fixed order. Allocate no
    /// more than each part's remaining price increase across incident rows.
    /// The entire pass must fit the remaining check ledger. Each price and
    /// each literal in the test and capacity update is charged up front.
    pub(super) fn check_gap(
        index: &Index<'_>,
        groups: &[Vec<usize>],
        checks: &mut u64,
    ) -> Option<(u64, Self)> {
        let n = index.excluded.len();
        *checks = checks.checked_sub(Self::allowance(index))?;
        let mut rank = vec![0; n];
        let mut choices = vec![0; n];
        let mut capacity = vec![0; n];
        let mut minimum = 0;
        for (k, &i) in groups.iter().flatten().enumerate() {
            rank[i] = k;
            let mut first = (i64::MAX, 0);
            let mut second = i64::MAX;
            for (j, &price) in index.costs(i).iter().enumerate() {
                if price < first.0 {
                    second = first.0;
                    first = (price, j);
                } else {
                    second = second.min(price);
                }
            }
            minimum += first.0 as u64;
            choices[i] = first.1;
            capacity[i] = (second - first.0) as u64;
        }
        let mut closing = vec![Vec::new(); n];
        for &i in groups.iter().flatten() {
            for &row in &index.excluded[i] {
                let mut last = 0;
                if row.iter().all(|&(i, j)| {
                    last = last.max(rank[i]);
                    choices[i] == j
                }) {
                    closing[last].push(row);
                }
            }
        }
        let mut charges = vec![];
        let mut lower = minimum;
        for row in closing.into_iter().flatten() {
            let charge = row.iter().map(|&(i, _)| capacity[i]).min()?;
            if charge != 0 {
                for &(i, _) in row {
                    capacity[i] -= charge;
                }
                // A feasible witness exists, hence at least one member of
                // a violated tuple has a finite deviation.
                lower = lower.checked_add(charge)?;
                charges.push((row.to_vec(), charge));
            }
        }
        Some((lower, Self { minimum, charges }))
    }
}
