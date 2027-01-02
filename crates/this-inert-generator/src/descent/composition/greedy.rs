//! Greedy proposals for exactly-one domains. No SAT calls or backtracking.
//! Look ahead one decision. On difficult instances also probe each remaining
//! value once per trial before committing.
//! An estimate orders trials. It never eliminates a branch of the exact search.
mod exchange;

use super::{Pick, Problem, Strategy, Work, model::MAX_PARTS, search::Index};
use std::{borrow::Cow, cell::OnceCell, cmp::Reverse};

/// A checked assignment or an abstention. Neither outcome proves anything
/// about other assignments, optimality or the projected answer.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Greedy {
    pub selected: Option<Vec<usize>>,
    pub cost: Option<u64>,
    pub steps: u64,
    /// Direct, prefix and lookahead choices committed, excluding batch repairs.
    pub decisions: usize,
    /// Values tried by forward lookahead, including failed trials.
    pub trials: usize,
    /// Components that required the stronger probing pass.
    pub probes: usize,
    /// Strictly improving local moves committed after lookahead.
    pub repairs: usize,
    /// Strictly profitable proposals touching more than two parts that
    /// reached validation. A further constraint may still reject them.
    pub wide_trials: usize,
    /// Largest accepted local exchange, including one-part cleanups.
    pub widest: usize,
    /// The allowance ended, possibly after finding a complete assignment.
    pub exhausted: bool,
    /// Included in steps. Zero on the original adaptive path.
    pub coordination_steps: u64,
    /// Distinct joint moves evaluated within each round of cooperation.
    pub coalitions: u64,
    /// Strict improvements committed by cooperation.
    pub improvements: u64,
}

struct Fuel {
    left: u64,
    decisions: usize,
    trials: usize,
    probes: usize,
    repairs: usize,
    wide_trials: usize,
    widest: usize,
    exhausted: bool,
    coordination_steps: u64,
    coalitions: u64,
    improvements: u64,
}

impl Fuel {
    fn new(left: u64) -> Self {
        Self {
            left,
            decisions: 0,
            trials: 0,
            probes: 0,
            repairs: 0,
            wide_trials: 0,
            widest: 0,
            exhausted: false,
            coordination_steps: 0,
            coalitions: 0,
            improvements: 0,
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
    fn finish(self, p: &Problem, steps: u64, choice: Option<Choice>) -> Result<Greedy, String> {
        let cost = choice.as_ref().map(|x| x.0 as u64);
        let selected = choice.map(|x| x.1);
        if let Some(picks) = &selected {
            if p.read_cost(picks) != cost {
                return Err("invalid greedy proposal".into());
            }
        }
        Ok(Greedy {
            selected,
            cost,
            steps: steps - self.left,
            decisions: self.decisions,
            trials: self.trials,
            probes: self.probes,
            repairs: self.repairs,
            wide_trials: self.wide_trials,
            widest: self.widest,
            exhausted: self.exhausted,
            coordination_steps: self.coordination_steps,
            coalitions: self.coalitions,
            improvements: self.improvements,
        })
    }
}

type Choice = (i64, Vec<usize>);

/// One component in local coordinates. Each row closes at its last part.
struct Group<'a> {
    costs: Vec<&'a [i64]>,
    rows: Vec<Cow<'a, [Pick]>>,
    degree: Vec<usize>,
    validation_limit: u64,
    forced: bool,
    safe_defaults: bool,
    monotone: bool,
    incident: OnceCell<Occurrences>,
}

/// Rows for each (part, option) in one flat array, built only if a fixed
/// option must be propagated or a local move needs checking.
struct Occurrences {
    base: Vec<usize>,
    offsets: Vec<usize>,
    rows: Vec<usize>,
}

impl Occurrences {
    fn new(group: &Group<'_>) -> Self {
        let mut size = 0;
        let mut base = Vec::with_capacity(group.costs.len());
        for costs in &group.costs {
            base.push(size);
            size += costs.len();
        }
        let mut offsets = vec![0; size + 1];
        for row in &group.rows {
            for &(i, j) in row.iter() {
                offsets[base[i] + j + 1] += 1;
            }
        }
        for k in 1..offsets.len() {
            offsets[k] += offsets[k - 1];
        }
        let mut rows = vec![0; offsets[size]];
        // Fill backwards so each list keeps the canonical traversal order.
        for (r, row) in group.rows.iter().enumerate().rev() {
            for &(i, j) in row.iter() {
                let end = &mut offsets[base[i] + j + 1];
                *end -= 1;
                rows[*end] = r;
            }
        }
        offsets.rotate_left(1);
        offsets[size] = rows.len();
        Self {
            base,
            offsets,
            rows,
        }
    }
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

fn minima(prices: impl Iterator<Item = (i64, usize)>) -> ((i64, usize), (i64, usize)) {
    let mut best = (i64::MAX, 0);
    let mut second = best;
    for price in prices {
        if price < best {
            second = best;
            best = price;
        } else {
            second = second.min(price);
        }
    }
    (best, second)
}

impl<'a> Group<'a> {
    fn new(index: &'a Index<'_>, parts: &[usize]) -> Self {
        let mut local = [0; MAX_PARTS];
        let mut degree = vec![0; parts.len()];
        let mut mentioned = [0u32; MAX_PARTS];
        let mut forced = false;
        let mut count = 0;
        let mut costs = Vec::with_capacity(parts.len());
        for (i, &part) in parts.iter().enumerate() {
            local[part] = i;
            let prices = index.costs(part);
            forced |= prices.len() == 1;
            costs.push(prices);
            count += index.excluded[part].len();
        }
        let mut validation_limit = 0;
        let mut rows = Vec::with_capacity(count);
        for &i in parts {
            for &tuple in &index.excluded[i] {
                forced |= tuple.len() == 1;
                // At most one visit per changed part in a tuple.
                validation_limit += (tuple.len() as u64).pow(2);
                let mut unchanged = true;
                for &(part, value) in tuple {
                    mentioned[local[part]] |= 1 << value;
                    degree[local[part]] += 1;
                    unchanged &= local[part] == part;
                }
                if unchanged && tuple.is_sorted() {
                    rows.push(Cow::Borrowed(tuple));
                } else {
                    let mut row: Vec<_> = tuple.iter().map(|&(i, j)| (local[i], j)).collect();
                    row.sort_unstable();
                    rows.push(Cow::Owned(row));
                }
            }
        }
        rows.sort_unstable_by_key(|r| r.last().unwrap().0);
        let safe_defaults = costs
            .iter()
            .enumerate()
            .all(|(i, domain)| (mentioned[i].count_ones() as usize) < domain.len());
        let monotone = mentioned[..parts.len()]
            .iter()
            .all(|mask| mask.count_ones() <= 1);
        Self {
            costs,
            rows,
            degree,
            validation_limit,
            monotone,
            forced,
            safe_defaults,
            incident: OnceCell::new(),
        }
    }

    fn affected(&self, (i, j): Pick) -> &[usize] {
        let index = self.incident.get_or_init(|| Occurrences::new(self));
        let k = index.base[i] + j;
        &index.rows[index.offsets[k]..index.offsets[k + 1]]
    }

    fn domains(&self) -> Vec<u32> {
        self.costs
            .iter()
            .map(|c| u32::MAX >> (u32::BITS as usize - c.len()))
            .collect()
    }

    /// The original input-order policy is an incumbent, including its
    /// deterministic tie break. Each closing row is examined once.
    fn prefix(&self, fuel: &mut Fuel) -> Option<(Choice, bool)> {
        let mut chosen = Vec::with_capacity(self.costs.len());
        let mut tight = true;
        let mut cost = 0;
        let mut rows = self.rows.iter().peekable();
        for (i, costs) in self.costs.iter().enumerate() {
            let mut banned = 0u32;
            let mut unary = 0u32;
            while let Some(row) = rows.next_if(|row| row.last().unwrap().0 == i) {
                fuel.pay(row.len())?;
                let (&(_, j), before) = row.split_last().unwrap();
                if before.is_empty() {
                    unary |= 1 << j;
                }
                if before.iter().all(|&(k, v)| chosen[k] == v) {
                    banned |= 1 << j;
                }
            }
            fuel.pay(costs.len())?;
            let mut minimum = i64::MAX;
            let mut allowed = (i64::MAX, 0);
            for (j, &price) in costs.iter().enumerate() {
                if unary & (1 << j) == 0 {
                    minimum = minimum.min(price);
                    if banned & (1 << j) == 0 && price < allowed.0 {
                        allowed = (price, j);
                    }
                }
            }
            if allowed.0 == i64::MAX {
                return None;
            }
            tight &= minimum == allowed.0;
            chosen.push(allowed.1);
            cost += allowed.0;
            fuel.decisions += 1;
        }
        Some(((cost, chosen), tight))
    }

    // A tuple can become unit or conflicting only when another part
    // becomes fixed. After the initial scan revisit just those neighbors.
    fn propagate(
        &self,
        masks: &mut [u32],
        mut fixed: Option<usize>,
        fuel: &mut Fuel,
    ) -> Option<()> {
        let mut pending = Vec::new();
        loop {
            let forced = fixed.map(|i| (i, masks[i].trailing_zeros() as usize));
            let mut visit = |row: &[Pick]| {
                fuel.pay(row.len())?;
                let mut free = None;
                for &(i, j) in row {
                    let bit = 1 << j;
                    if masks[i] & bit == 0 {
                        return Some(());
                    }
                    if masks[i] != bit && free.replace((i, bit)).is_some() {
                        return Some(());
                    }
                }
                let (i, bit) = free?;
                masks[i] &= !bit;
                // Removing the only value mentioned for a part leaves
                // no incident row to revisit on its new singleton.
                if !self.monotone && masks[i].is_power_of_two() {
                    pending.push(i);
                }
                Some(())
            };
            if let Some((i, j)) = forced {
                for &k in self.affected((i, j)) {
                    visit(&self.rows[k])?;
                }
            } else {
                for row in &self.rows {
                    visit(row)?;
                }
            }
            fixed = pending.pop();
            if fixed.is_none() {
                return Some(());
            }
        }
    }

    // Estimate the cost of a completion. To escape a tuple violated by the
    // cheapest remaining picks, pay at least one deviation. Only add these
    // regrets for disjoint sets of still-free parts.
    fn estimate(
        &self,
        masks: &[u32],
        fuel: &mut Fuel,
        incumbent: &Option<Choice>,
        scratch: &mut Scratch,
    ) -> Option<(i64, Step)> {
        let limit = incumbent.as_ref().map_or(i64::MAX, |x| x.0);
        let Scratch {
            cheapest,
            gaps,
            repairs,
            pending,
        } = scratch;
        cheapest.clear();
        gaps.clear();
        repairs.clear();
        pending.clear();
        let mut score = 0;
        let mut remaining = 0;
        for (&mask, costs) in masks.iter().zip(&self.costs) {
            let n = mask.count_ones();
            fuel.pay(n as usize)?;
            remaining += n;
            let (best, second) = minima(options(mask).map(|j| (costs[j], j)));
            score += best.0;
            // Adjusted prices are nonnegative. The partial sum is already
            // a valid floor for this child, even if it is never completed.
            if score >= limit {
                return Some((score, Step::Dominated));
            }
            cheapest.push(best.1);
            gaps.push((second.0 - best.0, second.1));
        }

        if remaining as usize == masks.len() {
            return Some((score, Step::Complete));
        }
        // The supports used to price deviations are disjoint. A member
        // is either still free, reserved without changing, or escaping.
        #[derive(Clone, Copy, PartialEq, Eq)]
        enum Use {
            Free,
            Reserved,
            Escape,
        }
        let mut used = [Use::Free; MAX_PARTS];
        let mut blocked = false;
        let mut next = None;
        let priority = |i: usize| {
            (
                masks[i].count_ones(),
                Reverse(gaps[i].0),
                Reverse(self.degree[i]),
                i,
            )
        };
        for (r, row) in self.rows.iter().enumerate() {
            fuel.pay(row.len())?;
            if !row.iter().all(|&(i, j)| cheapest[i] == j) {
                continue;
            }
            let mut disjoint = true;
            let mut escape = (i64::MAX, 0);
            let mut covered = false;
            for &(i, _) in row.iter() {
                if masks[i].is_power_of_two() {
                    continue;
                }
                if used[i] != Use::Free {
                    // Its priority was already considered on its first row.
                    disjoint = false;
                    covered |= used[i] == Use::Escape;
                    continue;
                }
                if next.is_none_or(|k| priority(i) < priority(k)) {
                    next = Some(i);
                }
                escape = escape.min((gaps[i].0, i));
            }
            if disjoint {
                let (extra, i) = escape;
                score += extra;
                if score >= limit {
                    return Some((score, Step::Dominated));
                }
                repairs.push((i, gaps[i].1));
                for &(i, _) in row.iter() {
                    used[i] = Use::Reserved;
                }
                used[i] = Use::Escape;
            } else if !covered {
                // With no remaining free member, no later disjoint
                // deviation can rescue this row. Keep computing the floor.
                blocked |= escape.0 == i64::MAX;
                if self.monotone && !blocked {
                    pending.push(r);
                }
            }
        }
        if let Some(part) = next {
            if blocked {
                return Some((score, Step::Trial { part, remaining }));
            }
            for &(i, j) in repairs.iter() {
                cheapest[i] = j;
            }
            // With one forbidden value per part, escaping a violated row
            // cannot activate a new one. Only the overlapping rows remain.
            let mut conflicts = |row: &[Pick]| {
                fuel.pay(row.len())?;
                Some(row.iter().all(|&(i, j)| cheapest[i] == j))
            };
            let trial = Step::Trial { part, remaining };
            if self.monotone {
                for &r in pending.iter() {
                    if conflicts(&self.rows[r])? {
                        return Some((score, trial));
                    }
                }
            } else {
                for row in &self.rows {
                    if conflicts(row)? {
                        return Some((score, trial));
                    }
                }
            }
        }
        Some((score, Step::Complete))
    }

    // One extra sweep for a difficult trial: can each remaining value
    // survive propagation on its own? No recursion or search tree.
    fn probe(&self, masks: &mut [u32], fuel: &mut Fuel) -> Option<()> {
        let mut probe = Vec::new();
        for i in 0..masks.len() {
            if masks[i].is_power_of_two() {
                continue;
            }
            for j in options(masks[i]) {
                fuel.pay(masks.len())?;
                probe.clear();
                probe.extend_from_slice(masks);
                probe[i] = 1 << j;
                if self.propagate(&mut probe, Some(i), fuel).is_none() {
                    if fuel.exhausted {
                        return None;
                    }
                    masks[i] &= !(1 << j);
                    if masks[i].is_power_of_two() {
                        self.propagate(masks, Some(i), fuel)?;
                        break;
                    }
                }
            }
        }
        Some(())
    }

    // The returned floor is local to this heuristic. A complete split on
    // the first variable strengthens it to the minimum of the child floors.
    // Once a witness reaches it, neither probing nor repair can help.
    fn anticipate(&self, saved: &mut Option<Choice>, fuel: &mut Fuel) -> Option<i64> {
        let mut initial = self.domains();
        if self.forced {
            self.propagate(&mut initial, None, fuel)?;
        }
        let mut scratch = Scratch::new(initial.len());
        let (mut floor, first_step) = self.estimate(&initial, fuel, saved, &mut scratch)?;
        let first = match first_step {
            Step::Dominated => return Some(floor),
            Step::Complete => {
                *saved = Some((floor, scratch.cheapest));
                return Some(floor);
            }
            Step::Trial { part, .. } => part,
        };

        // Both passes start with exactly the same propagated domains.
        for probe in [false, true] {
            // If each part has a value absent from every tuple, a propagated
            // single choice always extends: assign all other free parts
            // their absent values. Probing would repeat the first pass.
            if probe && self.safe_defaults {
                break;
            }
            fuel.probes += usize::from(probe);
            let mut branch;
            let mut masks = initial.as_slice();
            let mut i = first;
            let mut at_root = true;
            loop {
                let mut best = None;
                let mut least = i64::MAX;
                for j in options(masks[i]) {
                    fuel.pay(masks.len())?;
                    fuel.trials += 1;
                    let mut trial = masks.to_vec();
                    trial[i] = 1 << j;
                    if self.propagate(&mut trial, Some(i), fuel).is_none()
                        || (probe && self.probe(&mut trial, fuel).is_none())
                    {
                        if fuel.exhausted {
                            return None;
                        }
                        continue;
                    }
                    let (score, step) = self.estimate(&trial, fuel, saved, &mut scratch)?;
                    least = least.min(score);
                    match step {
                        Step::Dominated => continue,
                        Step::Trial { part, remaining } => {
                            let key = (score, Reverse(remaining), j);
                            if best.as_ref().is_none_or(|(old, _, _)| key < *old) {
                                best = Some((key, trial, part));
                            }
                        }
                        Step::Complete => {
                            // Save immediately. The next sibling might time out.
                            let picks = std::mem::take(&mut scratch.cheapest);
                            scratch.cheapest = saved
                                .replace((score, picks))
                                .map(|(_, v)| v)
                                .unwrap_or_default();
                            if score == floor {
                                return Some(floor);
                            }
                        }
                    }
                }
                if at_root {
                    if least == i64::MAX {
                        return None;
                    }
                    floor = floor.max(least);
                }
                if saved.as_ref().is_some_and(|x| x.0 <= floor) {
                    return Some(floor);
                }
                let Some(((score, _, _), trial, next)) = best else {
                    break;
                };
                if saved.as_ref().is_some_and(|x| x.0 <= score) {
                    break;
                }
                branch = trial;
                masks = &branch;
                i = next;
                fuel.decisions += 1;
                at_root = false;
            }
        }
        Some(floor)
    }

    // Only tuples containing a newly selected option can become violated.
    // Outer None means interrupted. An inner None means no conflict.
    fn blocker(
        &self,
        picks: &[usize],
        change: Pick,
        other: Option<Pick>,
        fuel: &mut Fuel,
    ) -> Option<Option<&[Pick]>> {
        for &r in self.affected(change) {
            let row = &self.rows[r];
            fuel.pay(row.len())?;
            if row.iter().all(|&(i, j)| {
                if i == change.0 {
                    return j == change.1;
                }
                if let Some((k, v)) = other {
                    if i == k {
                        return j == v;
                    }
                }
                picks[i] == j
            }) {
                return Some(Some(row));
            }
        }
        Some(None)
    }

    // Keep an already validated pair if the next candidate runs out
    // of credit. Neither pick is written during this comparison.
    fn partner(
        &self,
        picks: &[usize],
        change: Pick,
        saving: i64,
        row: &[Pick],
        fuel: &mut Fuel,
    ) -> Option<(i64, Pick)> {
        let mut best = None;
        for &(k, _) in row {
            if k == change.0 {
                continue;
            }
            for (v, &extra) in self.costs[k].iter().enumerate() {
                if fuel.pay(1).is_none() {
                    return best;
                }
                let net = saving + self.costs[k][picks[k]] - extra;
                if v == picks[k] || net <= best.map_or(0, |(gain, _)| gain) {
                    continue;
                }
                let companion = (k, v);
                if matches!(
                    self.blocker(picks, change, Some(companion), fuel),
                    Some(None)
                ) && matches!(
                    self.blocker(picks, companion, Some(change), fuel),
                    Some(None)
                ) {
                    best = Some((net, companion));
                }
                if fuel.exhausted {
                    return best;
                }
            }
        }
        best
    }

    // One sweep of strictly improving moves. If a cheaper substitution
    // breaks a tuple, any single companion that could rescue it must
    // occur in that tuple. Check both sets of affected rows before writing.
    fn repair(&self, (cost, picks): &mut Choice, floor: i64, fuel: &mut Fuel) -> Option<()> {
        for (i, prices) in self.costs.iter().enumerate() {
            for (j, &price) in prices.iter().enumerate() {
                if *cost <= floor {
                    return Some(());
                }
                fuel.pay(1)?;
                let saving = prices[picks[i]] - price;
                if saving <= 0 {
                    continue;
                }
                let change = (i, j);
                let gain = if let Some(row) = self.blocker(picks, change, None, fuel)? {
                    let Some((gain, (k, v))) = self.partner(picks, change, saving, row, fuel)
                    else {
                        continue;
                    };
                    picks[k] = v;
                    fuel.widest = fuel.widest.max(2);
                    gain
                } else {
                    fuel.widest = fuel.widest.max(1);
                    saving
                };
                picks[i] = j;
                *cost -= gain;
                fuel.repairs += 1;
            }
        }
        Some(())
    }
}

enum Step {
    Dominated,
    Complete,
    Trial { part: usize, remaining: u32 },
}

struct Scratch {
    cheapest: Vec<usize>,
    gaps: Vec<(i64, usize)>,
    repairs: Vec<Pick>,
    pending: Vec<usize>,
}

impl Scratch {
    fn new(n: usize) -> Self {
        Self {
            cheapest: Vec::with_capacity(n),
            gaps: Vec::with_capacity(n),
            repairs: Vec::new(),
            pending: Vec::new(),
        }
    }
}

/// Local option indices for a native descent question. Skip singletons
/// and allowances too small for even one scan of the forbidden tuples.
pub(super) fn seed(
    index: &Index,
    parts: &[usize],
    steps: u64,
    strategy: Strategy,
    work: &mut Work,
) -> Option<Vec<usize>> {
    if parts.len() < 2 || steps < parts.len() as u64 {
        return None;
    }
    let minimum: usize = parts
        .iter()
        .flat_map(|&i| &index.excluded[i])
        .map(|t| t.len())
        .sum();
    if steps < (minimum + parts.len()) as u64 {
        return None;
    }
    if strategy == Strategy::Cooperative {
        // Reserve descent when even a nominal root scan, a complete
        // smallest split and a repair scan would exceed the seed slice.
        // This is a scheduling estimate, never a feasibility test.
        let domains = parts.iter().map(|&i| index.costs(i).len());
        let scan = minimum + domains.clone().sum::<usize>();
        let width = domains.filter(|&n| n > 1).min()?;
        if steps < (2 * scan + width * (scan + parts.len())) as u64 {
            return None;
        }
    }
    let mut fuel = Fuel::new(steps);
    let group = Group::new(index, parts);
    let mut best = None;
    let floor = group.anticipate(&mut best, &mut fuel);
    if let (Some(floor), Some(choice)) = (floor, &mut best) {
        let before = fuel.repairs;
        group.repair(choice, floor, &mut fuel);
        let priced = group.extend(choice, floor, fuel.repairs != before, &mut fuel);
        if strategy == Strategy::Cooperative {
            group.coordinate(choice, floor, priced.flatten(), &mut fuel);
        }
    }
    work.greedy_steps += steps - fuel.left;
    work.greedy_trials += fuel.trials as u64;
    work.coordination_steps += fuel.coordination_steps;
    work.coalitions += fuel.coalitions;
    work.improvements += fuel.improvements;
    best.map(|x| x.1)
}

// A transient union-find avoids building both directions of every edge.
// Keep the original root order and ascending parts within each component.
fn components(index: &Index<'_>, order: &[usize]) -> Vec<Vec<usize>> {
    fn root(parent: &mut [usize], mut i: usize) -> usize {
        while parent[i] != i {
            parent[i] = parent[parent[i]];
            i = parent[i];
        }
        i
    }
    let mut parent: Vec<_> = (0..order.len()).collect();
    for (i, rows) in index.excluded.iter().enumerate() {
        let a = root(&mut parent, i);
        for row in rows {
            for &(j, _) in &row[1..] {
                let b = root(&mut parent, j);
                parent[b] = a;
            }
        }
    }
    let mut slots = [usize::MAX; MAX_PARTS];
    let mut groups = Vec::new();
    for &i in order {
        let r = root(&mut parent, i);
        if slots[r] == usize::MAX {
            slots[r] = groups.len();
            groups.push(Vec::new());
        }
        parent[i] = r;
    }
    for (i, r) in parent.into_iter().enumerate() {
        groups[slots[r]].push(i);
    }
    groups
}

struct Incumbent<'a> {
    parts: &'a [usize],
    group: Group<'a>,
    best: Option<Choice>,
    floor: Option<i64>,
    changed: bool,
    offers: Option<exchange::Offers>,
}

impl Problem {
    // When no two tuples share a variable, one cheapest escape per violated
    // tuple suffices. No incidence index or hypothesis trials are needed.
    // Observations use the general path to share penalty and exclusion logic.
    fn disjoint(&self, mut picks: Vec<usize>, fuel: &mut Fuel) -> Option<Choice> {
        // Reuse the validated order's storage, returning picks in source
        // order even when scales or dependencies reorder the parts.
        let need_escape = !self.forbidden.is_empty();
        let mut gaps = Vec::with_capacity(if need_escape { picks.len() } else { 0 });
        let mut cost = 0;
        for (part, selected) in self.parts.iter().zip(&mut picks) {
            fuel.pay(part.options.len())?;
            let prices = part
                .options
                .iter()
                .enumerate()
                .map(|(j, v)| (i64::from(v.cost), j));
            let (price, j) = if need_escape {
                let (best, second) = minima(prices);
                gaps.push((second.0 - best.0, second.1));
                best
            } else {
                prices.min()?
            };
            *selected = j;
            cost += price;
            fuel.decisions += 1;
        }
        for row in &self.forbidden {
            fuel.pay(row.len())?;
            if row.iter().all(|&(i, j)| picks[i] == j) {
                let (extra, i) = row
                    .iter()
                    .filter(|&&(i, _)| self.parts[i].options.len() > 1)
                    .map(|&(i, _)| (gaps[i].0, i))
                    .min()?;
                cost += extra;
                picks[i] = gaps[i].1;
            }
        }
        Some((cost, picks))
    }

    /// Run only the bounded greedy policy. Charge one unit per option scanned,
    /// per mask copied and per unit of arity for each tuple evaluated.
    /// Validation and index construction have separate structural limits.
    /// No tool is executed.
    pub fn greedy(&self, steps: u64) -> Result<Greedy, String> {
        self.propose(steps, false)
    }

    /// The adaptive proposal followed by cooperation with its remaining
    /// credit. Like greedy(), this provides no certificate or projection.
    pub fn cooperate(&self, steps: u64) -> Result<Greedy, String> {
        self.propose(steps, true)
    }

    fn propose(&self, steps: u64, cooperate: bool) -> Result<Greedy, String> {
        let (order, disjoint) = self.validate()?;
        let mut fuel = Fuel::new(steps);
        if disjoint && self.observations.is_empty() {
            let choice = self.disjoint(order, &mut fuel);
            return fuel.finish(self, steps, choice);
        }
        if steps == 0 {
            fuel.exhausted = true;
            return fuel.finish(self, steps, None);
        }
        let index = Index::compile(self);
        let groups = components(&index, &order);
        let mut incumbents = Vec::with_capacity(groups.len());
        let mut selected = vec![usize::MAX; order.len()];
        let mut total = 0;
        // Buy every prefix first. If every pick is already cheapest under
        // the unary constraints, the component needs no lookahead at all.
        for parts in &groups {
            let group = Group::new(&index, parts);
            let prefix = group.prefix(&mut fuel);
            if fuel.exhausted {
                break;
            }
            match prefix {
                Some(((cost, picks), true)) => {
                    total += cost;
                    for (&i, j) in parts.iter().zip(picks) {
                        selected[i] = j;
                    }
                }
                other => incumbents.push(Incumbent {
                    parts,
                    group,
                    best: other.map(|x| x.0),
                    floor: None,
                    changed: false,
                    offers: None,
                }),
            }
        }
        // Rescue dead ends before polishing any already feasible group.
        // Defer all optional exchanges until every component has had its
        // original lookahead allowance, including on tight budgets.
        incumbents.sort_by_key(|item| item.best.is_some());
        for item in &mut incumbents {
            if fuel.exhausted {
                break;
            }
            item.floor = item.group.anticipate(&mut item.best, &mut fuel);
            if item.best.is_none() {
                break;
            }
        }
        // A wider exchange cannot take the allowance for another group's
        // existing one- and two-part improvements.
        for item in &mut incumbents {
            let Some(choice) = &mut item.best else { break };
            if let Some(lower) = item.floor {
                if fuel.exhausted {
                    break;
                }
                let before = fuel.repairs;
                item.group.repair(choice, lower, &mut fuel);
                item.changed = before != fuel.repairs;
            }
        }
        for item in &mut incumbents {
            let Some(choice) = &mut item.best else { break };
            if let Some(lower) = item.floor {
                let offers = item.group.extend(choice, lower, item.changed, &mut fuel);
                if cooperate {
                    item.offers = offers.flatten();
                }
            }
        }
        // Every component has finished the original policy. No joint
        // proposal can preempt an improvement on another component.
        for item in incumbents {
            let Some(mut choice) = item.best else { break };
            if let (true, Some(lower)) = (cooperate, item.floor) {
                item.group
                    .coordinate(&mut choice, lower, item.offers, &mut fuel);
            }
            let parts = item.parts;
            total += choice.0;
            for (&i, j) in parts.iter().zip(choice.1) {
                selected[i] = j;
            }
        }
        let complete = !selected.contains(&usize::MAX);
        fuel.finish(self, steps, complete.then_some((total, selected)))
    }
}
