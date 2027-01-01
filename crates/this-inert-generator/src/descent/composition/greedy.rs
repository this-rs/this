//! Greedy proposals for exactly-one domains. No SAT calls or backtracking.
//! Look ahead one decision. On difficult instances also probe each remaining
//! value once per trial before committing.
//! An estimate orders trials. It never eliminates a branch of the exact search.
use super::{Pick, Problem, model::MAX_PARTS, search::Index};
use std::cmp::Reverse;

/// A checked assignment or an abstention. Neither outcome proves anything
/// about other assignments, optimality or the projected answer.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Greedy {
    pub selected: Option<Vec<usize>>,
    pub cost: Option<u64>,
    pub steps: u64,
    /// Prefix and lookahead choices committed, excluding forced values and batch repairs.
    pub decisions: usize,
    /// The allowance ended, possibly after finding a complete assignment.
    pub exhausted: bool,
}

struct Fuel {
    left: u64,
    decisions: usize,
    exhausted: bool,
}

impl Fuel {
    fn new(left: u64) -> Self {
        Self {
            left,
            decisions: 0,
            exhausted: false,
        }
    }

    fn pay(&mut self, n: usize) -> Option<()> {
        if self.left < n as u64 {
            self.left = 0;
            self.exhausted = true;
            return None;
        }
        self.left -= n as u64;
        Some(())
    }
}

/// One component in local coordinates. Each row closes at its last part.
struct Group<'a> {
    costs: Vec<&'a [i64]>,
    rows: Vec<Vec<Pick>>,
    degree: Vec<usize>,
}

fn options(mut mask: u32) -> impl Iterator<Item = usize> {
    std::iter::from_fn(move || {
        if mask == 0 {
            return None;
        }
        let j = mask.trailing_zeros() as usize;
        mask &= mask - 1;
        Some(j)
    })
}

impl<'a> Group<'a> {
    fn new(index: &'a Index, parts: &[usize]) -> Self {
        let mut local = [0; MAX_PARTS];
        let mut degree = vec![0; parts.len()];
        for (i, &part) in parts.iter().enumerate() {
            local[part] = i;
        }
        let costs = parts.iter().map(|&i| index.costs[i].as_slice()).collect();
        let mut rows = vec![];
        for &i in parts {
            for tuple in &index.excluded[i] {
                let mut row: Vec<_> = tuple
                    .iter()
                    .map(|&(i, j)| {
                        degree[local[i]] += 1;
                        (local[i], j)
                    })
                    .collect();
                row.sort_unstable();
                rows.push(row);
            }
        }
        rows.sort_unstable_by_key(|r| r.last().unwrap().0);
        Self {
            costs,
            rows,
            degree,
        }
    }

    fn domains(&self) -> Vec<u32> {
        self.costs
            .iter()
            .map(|c| u32::MAX >> (u32::BITS as usize - c.len()))
            .collect()
    }

    /// The original input-order policy is an incumbent, including its
    /// deterministic tie break. Each closing row is examined once.
    fn prefix(&self, fuel: &mut Fuel) -> Option<(i64, Vec<usize>)> {
        let mut chosen = vec![];
        let mut cost = 0;
        let mut rows = self.rows.iter().peekable();
        for (i, costs) in self.costs.iter().enumerate() {
            let mut banned = 0u32;
            while let Some(row) = rows.next_if(|row| row.last().unwrap().0 == i) {
                fuel.pay(row.len())?;
                let (&(_, j), before) = row.split_last().unwrap();
                if before.iter().all(|&(k, v)| chosen[k] == v) {
                    banned |= 1 << j;
                }
            }
            fuel.pay(costs.len())?;
            let j = (0..costs.len())
                .filter(|&j| banned & (1 << j) == 0)
                .min_by_key(|&j| costs[j])?;
            chosen.push(j);
            cost += costs[j];
            fuel.decisions += 1;
        }
        Some((cost, chosen))
    }

    // A forbidden tuple with one free literal removes that value. If any
    // literal is already ruled out, the entire tuple is harmless.
    fn propagate(&self, masks: &mut [u32], fuel: &mut Fuel) -> Option<()> {
        loop {
            let mut changed = false;
            'row: for row in &self.rows {
                fuel.pay(row.len())?;
                let mut free = None;
                for &(i, j) in row {
                    let bit = 1 << j;
                    if masks[i] & bit == 0 {
                        continue 'row;
                    }
                    if masks[i] != bit && free.replace((i, bit)).is_some() {
                        continue 'row;
                    }
                }
                let (i, bit) = free?;
                masks[i] &= !bit;
                changed = true;
            }
            if !changed {
                return Some(());
            }
        }
    }

    // Estimate the cost of a completion. To escape a tuple violated by the
    // cheapest remaining picks, pay at least one deviation. Only add these
    // regrets for disjoint sets of still-free parts.
    fn estimate(&self, masks: &[u32], fuel: &mut Fuel) -> Option<Estimate> {
        let mut cheapest = Vec::with_capacity(masks.len());
        let mut gaps = Vec::with_capacity(masks.len());
        let mut score = 0;
        let mut remaining = 0;
        for (&mask, costs) in masks.iter().zip(&self.costs) {
            let n = mask.count_ones();
            fuel.pay(n as usize)?;
            remaining += n;
            let mut best = (i64::MAX, 0);
            let mut second = best;
            for j in options(mask) {
                if costs[j] < best.0 {
                    second = best;
                    best = (costs[j], j);
                } else {
                    second = second.min((costs[j], j));
                }
            }
            score += best.0;
            cheapest.push(best.1);
            gaps.push((second.0 - best.0, second.1));
        }

        let mut repairs = vec![];
        let mut used = [false; MAX_PARTS];
        let mut next = None;
        let priority = |i: usize| {
            (
                masks[i].count_ones(),
                Reverse(gaps[i].0),
                Reverse(self.degree[i]),
                i,
            )
        };
        for row in &self.rows {
            fuel.pay(row.len())?;
            if !row.iter().all(|&(i, j)| cheapest[i] == j) {
                continue;
            }
            let mut disjoint = true;
            let mut escape = (i64::MAX, 0);
            for &(i, _) in row {
                if masks[i].is_power_of_two() {
                    continue;
                }
                if next.is_none_or(|k| priority(i) < priority(k)) {
                    next = Some(i);
                }
                disjoint &= !used[i];
                escape = escape.min((gaps[i].0, i));
            }
            // Propagation would have refused a fully forced conflict.
            if disjoint {
                let (extra, i) = escape;
                score += extra;
                repairs.push((i, gaps[i].1));
                for &(i, _) in row {
                    used[i] = true;
                }
            }
        }
        // Try the disjoint deviations together before a full round of
        // lookahead. A repair can violate a previously satisfied row.
        if !repairs.is_empty() {
            for (i, j) in repairs {
                cheapest[i] = j;
            }
            let mut valid = true;
            for row in &self.rows {
                fuel.pay(row.len())?;
                if row.iter().all(|&(i, j)| cheapest[i] == j) {
                    valid = false;
                    break;
                }
            }
            if valid {
                next = None;
            }
        }
        Some(Estimate {
            score,
            remaining,
            next,
            cheapest,
        })
    }

    // One extra sweep for a difficult trial: can each remaining value
    // survive propagation on its own? No recursion or search tree.
    fn probe(&self, masks: &mut [u32], fuel: &mut Fuel) -> Option<()> {
        for i in 0..masks.len() {
            if masks[i].is_power_of_two() {
                continue;
            }
            for j in options(masks[i]) {
                fuel.pay(masks.len())?;
                let mut probe = masks.to_vec();
                probe[i] = 1 << j;
                if self.propagate(&mut probe, fuel).is_none() {
                    if fuel.exhausted {
                        return None;
                    }
                    masks[i] &= !(1 << j);
                    if masks[i] == 0 {
                        return None;
                    }
                }
            }
        }
        self.propagate(masks, fuel)
    }

    fn propose(&self, fuel: &mut Fuel) -> Option<(i64, Vec<usize>)> {
        let mut saved = None;
        for probe in [false, true] {
            let mut masks = self.domains();
            if self.propagate(&mut masks, fuel).is_none() {
                break;
            }
            let Some(state) = self.estimate(&masks, fuel) else {
                break;
            };
            let Some(mut i) = state.next else {
                return Some((state.score, state.cheapest));
            };
            // A complete trial remains useful even if the preferred trial
            // gets stuck or the allowance ends while scoring its siblings.
            loop {
                let mut best = None;
                for j in options(masks[i]) {
                    if fuel.pay(masks.len()).is_none() {
                        return saved;
                    }
                    let mut trial = masks.clone();
                    trial[i] = 1 << j;
                    if self.propagate(&mut trial, fuel).is_none()
                        || (probe && self.probe(&mut trial, fuel).is_none())
                    {
                        if fuel.exhausted {
                            return saved;
                        }
                        continue;
                    }
                    let Some(outcome) = self.estimate(&trial, fuel) else {
                        return saved;
                    };
                    if let Some(next) = outcome.next {
                        let key = (outcome.score, Reverse(outcome.remaining), j);
                        if best.as_ref().is_none_or(|(old, _, _)| key < *old) {
                            best = Some((key, trial, next));
                        }
                    } else if saved.as_ref().is_none_or(|x| outcome.score < x.0) {
                        saved = Some((outcome.score, outcome.cheapest));
                        if outcome.score == state.score {
                            return saved;
                        }
                    }
                }
                let Some(((score, _, _), trial, next)) = best else {
                    break;
                };
                if saved.as_ref().is_some_and(|x| x.0 <= score) {
                    break;
                }
                (masks, i) = (trial, next);
                fuel.decisions += 1;
            }
        }
        saved
    }
}

struct Estimate {
    score: i64,
    remaining: u32,
    next: Option<usize>,
    cheapest: Vec<usize>,
}

/// Local option indices for a native descent question. Skip singletons
/// and allowances too small for even one scan of the forbidden tuples.
pub(super) fn seed(index: &Index, parts: &[usize], steps: u64) -> (Option<Vec<usize>>, u64) {
    if parts.len() < 2 || steps < parts.len() as u64 {
        return (None, 0);
    }
    let minimum: usize = parts
        .iter()
        .flat_map(|&i| &index.excluded[i])
        .map(Vec::len)
        .sum();
    if steps < (minimum + parts.len()) as u64 {
        return (None, 0);
    }
    let mut fuel = Fuel::new(steps);
    let selected = Group::new(index, parts).propose(&mut fuel).map(|p| p.1);
    (selected, steps - fuel.left)
}

impl Problem {
    /// Run only the bounded greedy policy. Charge one unit per option scanned,
    /// per mask copied and per unit of arity for each tuple evaluated. Like descent, validation and index
    /// construction have separate structural limits. No tool is executed.
    pub fn greedy(&self, steps: u64) -> Result<Greedy, String> {
        let order = self.order()?;
        let index = Index::new(self);
        let mut fuel = Fuel::new(steps);
        let mut groups = index.components(&order);
        let mut incumbents = Vec::new();
        // Keep all affordable input-order decisions before spending anything
        // on lookahead. Distinct components have no shared value constraint.
        for parts in &mut groups {
            parts.sort_unstable();
            let group = Group::new(&index, parts);
            let baseline = group.prefix(&mut fuel);
            incumbents.push((parts.as_slice(), group, baseline));
            if fuel.exhausted {
                break;
            }
        }
        // Rescue dead ends before polishing any already feasible group.
        // Each group gets at most one call to propose, even after a rescue.
        let mut selected = vec![usize::MAX; order.len()];
        let mut total = 0;
        incumbents.sort_by_key(|(_, _, best)| best.is_some());
        for (parts, group, mut best) in incumbents {
            if !fuel.exhausted && parts.len() > 1 {
                best = best
                    .into_iter()
                    .chain(group.propose(&mut fuel))
                    .min_by_key(|x| x.0);
            }
            let Some((cost, picks)) = best else { break };
            total += cost;
            for (&i, j) in parts.iter().zip(picks) {
                selected[i] = j;
            }
        }
        let complete = !selected.contains(&usize::MAX);
        if complete && self.read_cost(&selected) != Some(total as u64) {
            return Err("invalid greedy proposal".into());
        }
        Ok(Greedy {
            selected: complete.then_some(selected),
            cost: complete.then_some(total as u64),
            steps: steps - fuel.left,
            decisions: fuel.decisions,
            exhausted: fuel.exhausted,
        })
    }
}
