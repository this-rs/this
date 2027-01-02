//! The checking side. A scenario is read against the theory as written, never against the
//! clauses; a refutation is replayed by unit propagation that shares no code with the
//! search; what the repairs claim is counted again by routines of their own.
use super::engine::by_size;
use super::*;
use crate::cdcl_open::{Metrics, Options, Witness};

/// Literals a proof may hold.
const PROOF_LITERALS: u64 = 2_000_000;

/// Cores a hunt or a recount goes through as they come, without telling groups apart.
const FEW: usize = 4;

/// Cores the two recounts go through one inside the other, at most: past that, nothing is
/// said, as when the fuel runs out. They call themselves once a core; conflicts found many
/// at a round can be more than a stack holds.
const DEEPEST: usize = 2_000;

pub(super) fn charge(left: &mut Budget, spent: &mut u64, m: &Metrics) {
    left.conflicts = left.conflicts.saturating_sub(m.conflicts);
    left.decisions = left.decisions.saturating_sub(m.decisions);
    left.propagations = left.propagations.saturating_sub(m.propagations);
    left.steps = left.steps.saturating_sub(m.steps);
    *spent += m.conflicts;
}

pub(super) fn exhausted(left: &Budget) -> bool {
    left.conflicts == 0 || left.decisions == 0 || left.propagations == 0 || left.steps == 0
}

/// Does the scenario accept the statement or the rule, as written?
pub(super) fn holds(t: &Theory, item: usize, s: &Scenario) -> bool {
    let all = |of: &[Lit]| of.iter().all(|&l| s.holds(l));
    let any = |of: &[Lit]| of.iter().any(|&l| s.holds(l));
    match &t.items[item].what {
        What::Statement { lit, .. } => s.holds(*lit),
        What::Domain(c) => s.picks[*c as usize].iter().filter(|on| **on).count() == 1,
        What::Rule { body, .. } => match body {
            Body::If {
                when,
                then,
                any: one,
            } => !all(when) || if *one { any(then) } else { all(then) },
            Body::Never(of) => !all(of),
            Body::Any(of) => any(of),
            Body::Count { min, max, of } => {
                let count = of.iter().filter(|&&l| s.holds(l)).count();
                *min <= count && count <= *max
            }
        },
    }
}

/// Check that the clauses have no model. Unit propagation alone is tried first: most of
/// what follows in a graph of claims follows that way, and the empty clause is then its
/// own proof. Otherwise a search writes a proof and the replay judges it.
#[cfg(test)]
pub(super) fn refute(
    vars: usize,
    clauses: &[Vec<i32>],
    left: &mut Budget,
    checks: &mut u64,
    spent: &mut u64,
) -> Option<Checker> {
    refute_with_budget(false, vars, clauses, left, checks, spent)
}

pub(super) fn refute_with_budget(
    strict: bool,
    vars: usize,
    clauses: &[Vec<i32>],
    left: &mut Budget,
    checks: &mut u64,
    spent: &mut u64,
) -> Option<Checker> {
    if clauses.iter().any(Vec::is_empty) {
        return Some(Checker::Evident);
    }
    let size: u64 = clauses.iter().map(|c| c.len() as u64 + 1).sum();
    // `rup_refutes` does not say what it spent: each replay is charged from above.
    let slice = (*checks).min(size.saturating_mul(4).saturating_add(64));
    *checks -= slice;
    if cdcl_open::rup_refutes(vars, clauses, &[], &[vec![]], slice) == Some(true) {
        return Some(Checker::Replay);
    }
    #[cfg(feature = "harness")]
    if !strict {
        if let Some(judged) = harnais(vars, clauses, left, spent) {
            return judged;
        }
    }
    if exhausted(left) || *checks == 0 {
        return None;
    }
    let options = Options {
        seed: 0,
        proof_literals: PROOF_LITERALS,
        branching: by_size(vars, clauses.len()),
        vivify: true,
        detect_xors: false,
    };
    let attempt = if strict {
        let mut solver = cdcl_open::Solver::new(Options {
            branching: cdcl_open::Branching::Activity,
            ..options
        });
        solver.reserve(vars).ok()?;
        for c in clauses {
            solver.add_clause(c).ok()?;
        }
        cdcl_open::Solver::solve_for_descent(&mut Some(solver), *left).ok()?
    } else {
        cdcl_open::solve(vars, clauses, *left, options).ok()?
    };
    charge(left, spent, &attempt.metrics);
    let Witness::Refuted {
        lemmas: Some(lemmas),
        ..
    } = attempt.witness
    else {
        return None;
    };
    if strict {
        return (cdcl_open::rup_replay(vars, clauses, &[], &lemmas, checks) == Some(true))
            .then_some(Checker::Replay);
    }
    let written: u64 = lemmas.iter().map(|c| c.len() as u64 + 1).sum();
    let slice = *checks;
    let replayed = cdcl_open::rup_refutes(vars, clauses, &[], &lemmas, slice);
    *checks = match replayed {
        None => 0,
        Some(_) => checks.saturating_sub(size.saturating_add(written).saturating_mul(8)),
    };
    (replayed == Some(true)).then_some(Checker::Replay)
}

/// The Harnais's verdict when the clauses fit its bounds: `Some(None)` when it finds a
/// model, a fault of the search on which nothing is claimed.
#[cfg(feature = "harness")]
fn harnais(
    vars: usize,
    clauses: &[Vec<i32>],
    left: &mut Budget,
    spent: &mut u64,
) -> Option<Option<Checker>> {
    use crate::route::{self, Rule};
    use this_harness::constraint_proof::{Checked, Cnf};
    const VARS: usize = 96;
    const CLAUSES: usize = 8_192;
    if vars > VARS || clauses.len() > CLAUSES || exhausted(left) {
        return None;
    }
    let cnf = Cnf {
        vars,
        clauses: clauses.to_vec(),
    };
    let solved = route::solve_verified(&cnf, left.conflicts.min(100_000) as u32);
    charge(left, spent, &solved.metrics);
    match (solved.verdict, solved.rule) {
        (Checked::Unsatisfiable, Some(rule)) => Some(Some(Checker::Harnais(match rule {
            Rule::Matching => Certificate::Hall,
            Rule::Parity => Certificate::Parity,
            Rule::Search => Certificate::Rup,
        }))),
        (Checked::Satisfiable, _) => Some(None),
        _ => None,
    }
}

/// The hunt for the cheapest set that takes a member from every core.
struct Hunt<'a> {
    cores: &'a [&'a Vec<usize>],
    weights: &'a [u64],
    found: &'a [Vec<usize>],
    best: Option<(u64, Vec<usize>)>,
    /// The members taken so far.
    on: Vec<bool>,
    /// The members of the cores the bound has counted, at the round they were counted in.
    counted: Vec<u32>,
    round: u32,
    /// The group of each core and of each member: cores that share a member, directly or
    /// through others, are one group; nothing taken in one meets a core of another.
    group_of_core: Vec<usize>,
    group_of: Vec<usize>,
    /// Per group: the members taken in it, and the least it costs with none taken.
    held: Vec<u32>,
    least: Vec<u64>,
    /// The least of every group no member of which is taken.
    untouched: u64,
}

impl<'a> Hunt<'a> {
    /// A hunt over `cores`, nothing taken: each group is owed what `least` says of it.
    fn over(
        cores: &'a [&'a Vec<usize>],
        weights: &'a [u64],
        found: &'a [Vec<usize>],
        group_of_core: Vec<usize>,
        group_of: Vec<usize>,
        least: Vec<u64>,
    ) -> Hunt<'a> {
        Hunt {
            cores,
            weights,
            found,
            best: None,
            on: vec![false; weights.len()],
            counted: vec![0; weights.len()],
            round: 0,
            group_of_core,
            group_of,
            held: vec![0; least.len()],
            untouched: least.iter().sum(),
            least,
        }
    }

    fn met(&self, core: &[usize]) -> bool {
        core.iter().any(|&g| self.on[g])
    }

    fn take(&mut self, g: usize) {
        self.on[g] = true;
        let group = self.group_of[g];
        if self.held[group] == 0 {
            self.untouched -= self.least[group];
        }
        self.held[group] += 1;
    }

    fn leave(&mut self, g: usize) {
        self.on[g] = false;
        let group = self.group_of[g];
        self.held[group] -= 1;
        if self.held[group] == 0 {
            self.untouched += self.least[group];
        }
    }

    /// What the cores not yet met cost at the least. A group nothing was taken from costs
    /// what it costs alone. In the others, cores that share no member each take a member
    /// of their own: the cheapest member of each, over a family of them picked in the order
    /// given.
    fn owed(&mut self) -> u64 {
        self.round += 1;
        let mut owed = self.untouched;
        for (at, core) in self.cores.iter().enumerate() {
            if self.held[self.group_of_core[at]] == 0
                || self.met(core)
                || core.iter().any(|&g| self.counted[g] == self.round)
            {
                continue;
            }
            let mut least = u64::MAX;
            for &g in core.iter() {
                self.counted[g] = self.round;
                least = least.min(self.weights[g]);
            }
            owed = owed.saturating_add(least);
        }
        owed
    }

    /// From `taken` at `cost`: every set worth trying, the narrowest core first and its
    /// members from the cheapest. Kept off the call stack: a thousand conflicts apart from
    /// one another are a thousand levels.
    fn go(&mut self, taken: &mut Vec<usize>, cost: u64, fuel: &mut u64) -> Option<()> {
        // Per level: the members of its core, how many were tried, the cost above it.
        let mut levels: Vec<(Vec<usize>, usize, u64)> = vec![];
        let mut arrived = Some(cost);
        loop {
            if let Some(cost) = arrived.take() {
                *fuel = fuel.checked_sub(1 + self.cores.len() as u64)?;
                // The core fewest members can meet, first: the narrowest branching.
                let open = self
                    .cores
                    .iter()
                    .filter(|core| !self.met(core))
                    .min_by_key(|core| core.len())
                    .copied();
                match open {
                    None => {
                        if !self.found.iter().any(|r| r.iter().all(|&g| self.on[g])) {
                            let mut set = taken.clone();
                            set.sort_unstable();
                            self.best = Some((cost, set));
                        }
                    }
                    Some(core) => {
                        // Nothing below can be cheaper than the best found: with thirty
                        // conflicts apart from one another, the cost alone left a billion
                        // sets to try.
                        let best = self.best.as_ref().map(|(best, _)| *best);
                        if best.is_none_or(|best| cost.saturating_add(self.owed()) < best) {
                            let mut members = core.clone();
                            members.sort_unstable_by_key(|&g| (self.weights[g], g));
                            levels.push((members, 0, cost));
                        }
                    }
                }
            }
            let Some((members, tried, above)) = levels.last_mut() else {
                return Some(());
            };
            let (above, back) = (*above, tried.checked_sub(1).map(|at| members[at]));
            let next = members.get(*tried).copied();
            *tried += 1;
            if let Some(g) = back {
                self.leave(g);
                taken.pop();
            }
            match next {
                Some(g)
                    if self
                        .best
                        .as_ref()
                        .is_none_or(|(best, _)| above + self.weights[g] < *best) =>
                {
                    self.take(g);
                    taken.push(g);
                    arrived = Some(above + self.weights[g]);
                }
                // No member left, or this one and the dearer ones after it cost too much.
                _ => {
                    levels.pop();
                }
            }
        }
    }
}

/// The cheapest set that takes a member from every core and does not hold all of a repair
/// already found; `Some(None)` when there is none. `None` when `fuel` runs out.
///
/// A few cores are hunted plainly: every set worth trying is tried sooner than groups are
/// told apart, and most conflicts are one or two. More are hunted by groups. Both give the
/// same set.
pub(super) fn cheapest_hitting(
    cores: &[Vec<usize>],
    weights: &[u64],
    found: &[Vec<usize>],
    fuel: &mut u64,
) -> Option<Option<Vec<usize>>> {
    if cores.len() <= FEW {
        hunted_plainly(cores, weights, found, fuel)
    } else {
        hunted_by_groups(cores, weights, found, fuel)
    }
}

/// [`cheapest_hitting`] with nothing but the cost to bound it: the narrowest core first,
/// its members from the cheapest, and nothing cut but what already costs as much as the
/// best. As many sets as the cores have ways out, one times the other.
pub(super) fn hunted_plainly(
    cores: &[Vec<usize>],
    weights: &[u64],
    found: &[Vec<usize>],
    fuel: &mut u64,
) -> Option<Option<Vec<usize>>> {
    fn go(
        cores: &[Vec<usize>],
        weights: &[u64],
        found: &[Vec<usize>],
        taken: &mut Vec<usize>,
        cost: u64,
        best: &mut Option<(u64, Vec<usize>)>,
        fuel: &mut u64,
    ) -> Option<()> {
        *fuel = fuel.checked_sub(1 + cores.len() as u64)?;
        let open = cores
            .iter()
            .filter(|core| !core.iter().any(|g| taken.contains(g)))
            .min_by_key(|core| core.len());
        let Some(core) = open else {
            if !found.iter().any(|r| r.iter().all(|g| taken.contains(g))) {
                let mut set = taken.clone();
                set.sort_unstable();
                *best = Some((cost, set));
            }
            return Some(());
        };
        let mut members = core.clone();
        members.sort_unstable_by_key(|&g| (weights[g], g));
        for g in members {
            let next = cost + weights[g];
            if best.as_ref().is_some_and(|(best, _)| next >= *best) {
                break;
            }
            taken.push(g);
            go(cores, weights, found, taken, next, best, fuel)?;
            taken.pop();
        }
        Some(())
    }
    let mut best = None;
    go(cores, weights, found, &mut vec![], 0, &mut best, fuel)?;
    Some(best.map(|(_, set)| set))
}

/// [`cheapest_hitting`] for many cores. Cores that share no member cannot help one another:
/// each group of cores that do is hunted alone first. With no repair to keep off, the
/// cheapest of each group together are the answer, the very set one hunt over all the cores
/// would have met first. With some, one hunt over all of them it is, bounded by what each
/// group is now known to cost.
pub(super) fn hunted_by_groups(
    cores: &[Vec<usize>],
    weights: &[u64],
    found: &[Vec<usize>],
    fuel: &mut u64,
) -> Option<Option<Vec<usize>>> {
    let members: u64 = cores.iter().map(|core| core.len() as u64 + 1).sum();
    *fuel = fuel.checked_sub(1 + members)?;
    // The members the cores name, numbered in their own order: nothing below is as long
    // as the theory, which a few conflicts in a hundred thousand statements would pay for
    // at every round.
    let mut named: Vec<usize> = cores.iter().flatten().copied().collect();
    named.sort_unstable();
    named.dedup();
    let place = |g: &usize| named.binary_search(g).ok();
    let cores: Vec<Vec<usize>> = cores
        .iter()
        .map(|core| core.iter().filter_map(place).collect())
        .collect();
    let cores = &cores[..];
    let weights: Vec<u64> = named.iter().map(|&g| weights[g]).collect();
    let weights = &weights[..];
    // A repair that names what no core does is never all taken: it keeps nothing off.
    let found: Vec<Vec<usize>> = found
        .iter()
        .filter_map(|repair| repair.iter().map(place).collect())
        .collect();
    let found = &found[..];
    let renamed = |set: Vec<usize>| -> Vec<usize> { set.into_iter().map(|at| named[at]).collect() };
    // The groups: from each core not yet in one, every core a shared member leads to.
    let mut stands: Vec<Vec<usize>> = vec![vec![]; weights.len()];
    for (at, core) in cores.iter().enumerate() {
        for &g in core {
            stands[g].push(at);
        }
    }
    const NONE: usize = usize::MAX;
    let mut group_of_core = vec![NONE; cores.len()];
    let mut group_of = vec![NONE; weights.len()];
    let mut groups: Vec<Vec<usize>> = vec![];
    for start in 0..cores.len() {
        if group_of_core[start] != NONE {
            continue;
        }
        let group = groups.len();
        let (mut reached, mut next) = (vec![start], 0);
        group_of_core[start] = group;
        while let Some(&at) = reached.get(next) {
            next += 1;
            for &g in &cores[at] {
                group_of[g] = group;
                for &other in &stands[g] {
                    if group_of_core[other] == NONE {
                        group_of_core[other] = group;
                        reached.push(other);
                    }
                }
            }
        }
        reached.sort_unstable();
        groups.push(reached);
    }
    // Each group alone, with no repair to keep off: its cheapest set and what it costs.
    // One hunt serves them all, over one group's cores at a time; held as touched from the
    // start, a group is bounded over its own cores.
    let in_groups: Vec<&Vec<usize>> = groups
        .iter()
        .flat_map(|of| of.iter().map(|&at| &cores[at]))
        .collect();
    let mut alone = Hunt {
        held: vec![1; groups.len()],
        ..Hunt::over(
            &[],
            weights,
            &[],
            vec![0; cores.len()],
            group_of.clone(),
            vec![0; groups.len()],
        )
    };
    let mut least = vec![0u64; groups.len()];
    let mut cheapest = vec![];
    let mut from = 0;
    for (group, of) in groups.iter().enumerate() {
        alone.cores = &in_groups[from..from + of.len()];
        from += of.len();
        alone.go(&mut vec![], 0, fuel)?;
        let Some((cost, set)) = alone.best.take() else {
            // A core no member can meet.
            return Some(None);
        };
        least[group] = cost;
        cheapest.extend(set);
    }
    if found.is_empty() {
        cheapest.sort_unstable();
        return Some(Some(renamed(cheapest)));
    }
    // A core of one member leaves no choice: all of them at once, in the order the hunt
    // would have taken them one level each. The cores they meet are met for good, and are
    // not looked at again at every step.
    let mut single = vec![false; weights.len()];
    let mut taken = vec![];
    for core in cores {
        if let [g] = core[..] {
            if !single[g] {
                single[g] = true;
                taken.push(g);
            }
        }
    }
    let open = |at: &usize| !cores[*at].iter().any(|&g| single[g]);
    let still: Vec<usize> = (0..cores.len()).filter(open).collect();
    let all: Vec<&Vec<usize>> = still.iter().map(|&at| &cores[at]).collect();
    let group_of_core = still.iter().map(|&at| group_of_core[at]).collect();
    let mut over_all = Hunt::over(&all, weights, found, group_of_core, group_of, least);
    let mut cost = 0u64;
    for &g in &taken {
        over_all.take(g);
        cost += weights[g];
    }
    over_all.go(&mut taken, cost, fuel)?;
    Some(over_all.best.map(|(_, set)| renamed(set)))
}

/// True when every set that takes a member from every core weighs at least `cost`. Counted
/// apart from [`cheapest_hitting`], with which it shares nothing: the members no set can
/// do without first, then the cores that share a member taken together and each such
/// group apart from the others, core after core in the order given, members in the order
/// given, and no other pruning than the cost itself. Groups that share nothing cannot help
/// one another: the least over all of them is the sum of the least of each.
pub(super) fn none_cheaper(
    cores: &[Vec<usize>],
    weights: &[u64],
    cost: u64,
    fuel: &mut u64,
) -> Option<bool> {
    /// A few cores, as they come: no set below `room` meets them all.
    fn few(
        cores: &[Vec<usize>],
        weights: &[u64],
        room: u64,
        on: &mut [bool],
        fuel: &mut u64,
    ) -> Option<bool> {
        *fuel = fuel.checked_sub(1 + cores.len() as u64)?;
        let mut open = None;
        for core in cores {
            if !core.iter().any(|&g| on[g]) {
                open = Some(core);
                break;
            }
        }
        let Some(core) = open else {
            // Every core is met, below the cost.
            return Some(false);
        };
        for &g in core {
            if weights[g] >= room {
                continue;
            }
            on[g] = true;
            let none = few(cores, weights, room - weights[g], on, fuel);
            on[g] = false;
            if !none? {
                return Some(false);
            }
        }
        Some(true)
    }
    if cost == 0 {
        return Some(true);
    }
    if cores.len() <= FEW {
        return few(cores, weights, cost, &mut vec![false; weights.len()], fuel);
    }
    /// The least weight below `room` of a set that meets every core, if there is one.
    fn walk(
        cores: &[&Vec<usize>],
        weights: &[u64],
        spent: u64,
        room: &mut u64,
        on: &mut [bool],
        depth: usize,
        fuel: &mut u64,
    ) -> Option<()> {
        *fuel = fuel.checked_sub(1 + cores.len() as u64)?;
        if depth > DEEPEST {
            return None;
        }
        let mut open = None;
        for core in cores {
            if !core.iter().any(|&g| on[g]) {
                open = Some(core);
                break;
            }
        }
        let Some(core) = open else {
            // Every core is met, below what was the least so far.
            *room = spent;
            return Some(());
        };
        for &g in core.iter() {
            if weights[g] >= *room - spent {
                continue;
            }
            on[g] = true;
            let went = walk(
                cores,
                weights,
                spent + weights[g],
                room,
                on,
                depth + 1,
                fuel,
            );
            on[g] = false;
            went?;
        }
        Some(())
    }
    let members: u64 = cores.iter().map(|core| core.len() as u64 + 1).sum();
    *fuel = fuel.checked_sub(1 + members)?;
    // What every set holds: the member of each core that has no other.
    let mut on = vec![false; weights.len()];
    let mut least = 0u64;
    for core in cores {
        if let [g] = core[..] {
            if !on[g] {
                on[g] = true;
                least = least.saturating_add(weights[g]);
            }
        }
    }
    // The cores still to meet, grouped by the members they share.
    let mut group: Vec<usize> = (0..weights.len()).collect();
    fn top(group: &mut [usize], mut g: usize) -> usize {
        while group[g] != g {
            group[g] = group[group[g]];
            g = group[g];
        }
        g
    }
    let open: Vec<&Vec<usize>> = cores
        .iter()
        .filter(|core| !core.iter().any(|&g| on[g]))
        .collect();
    for core in &open {
        let Some(&first) = core.first() else {
            // A core no member can meet: no set meets every core, so none is cheaper.
            return Some(true);
        };
        let into = top(&mut group, first);
        for &g in core.iter() {
            let from = top(&mut group, g);
            group[from] = into;
        }
    }
    let mut groups: BTreeMap<usize, Vec<&Vec<usize>>> = BTreeMap::new();
    for core in open {
        groups
            .entry(top(&mut group, core[0]))
            .or_default()
            .push(core);
    }
    for together in groups.values() {
        if least >= cost {
            break;
        }
        // Below what is left of the cost, or it does not matter how much.
        let mut room = cost - least;
        let before = room;
        walk(together, weights, 0, &mut room, &mut on, 0, fuel)?;
        if room == before {
            return Some(true);
        }
        least += room;
    }
    Some(least >= cost)
}

/// True when every set that takes a member from every core holds all of one of `found`.
/// Counted apart from [`cheapest_hitting`], as [`none_cheaper`] is.
pub(super) fn none_other(
    cores: &[Vec<usize>],
    found: &[Vec<usize>],
    size: usize,
    fuel: &mut u64,
) -> Option<bool> {
    fn walk(
        cores: &[Vec<usize>],
        found: &[Vec<usize>],
        on: &mut [bool],
        depth: usize,
        fuel: &mut u64,
    ) -> Option<bool> {
        *fuel = fuel.checked_sub(1 + cores.len() as u64 + found.len() as u64)?;
        if depth > DEEPEST {
            return None;
        }
        for repair in found {
            if repair.iter().all(|&g| on[g]) {
                return Some(true);
            }
        }
        let mut open = None;
        for core in cores {
            if !core.iter().any(|&g| on[g]) {
                open = Some(core);
                break;
            }
        }
        let Some(core) = open else {
            return Some(false);
        };
        for &g in core {
            on[g] = true;
            let none = walk(cores, found, on, depth + 1, fuel);
            on[g] = false;
            if !none? {
                return Some(false);
            }
        }
        Some(true)
    }
    // The member of a core that has no other is in every set: marked at once, so that a
    // thousand of them are not a thousand levels deep.
    *fuel = fuel.checked_sub(1 + cores.len() as u64)?;
    let mut on = vec![false; size];
    for core in cores {
        if let [g] = core[..] {
            on[g] = true;
        }
    }
    walk(cores, found, &mut on, 0, fuel)
}

/// Every literal unit propagation alone forces from the clauses, in the order it finds
/// them; `Some(None)` when it meets a contradiction. A literal found this way holds in
/// every model of the clauses: the search has no say in it. `None` when `fuel` runs out.
pub(super) fn propagated(
    vars: usize,
    clauses: &[&Vec<i32>],
    fuel: &mut u64,
) -> Option<Option<Vec<i32>>> {
    let (forced, emptied) = propagation(vars, clauses, true, fuel)?;
    Some(emptied.is_empty().then_some(forced))
}

/// [`propagated`] that goes on past a contradiction: every literal unit propagation forces,
/// and every clause it empties, each in the order it does. Clauses that share no variable
/// with an emptied one are propagated as if it were not there; what shares one is not to be
/// trusted past the first emptied clause among them.
pub(super) fn emptied(
    vars: usize,
    clauses: &[&Vec<i32>],
    fuel: &mut u64,
) -> Option<(Vec<i32>, Vec<usize>)> {
    propagation(vars, clauses, false, fuel)
}

fn propagation(
    vars: usize,
    clauses: &[&Vec<i32>],
    stop: bool,
    fuel: &mut u64,
) -> Option<(Vec<i32>, Vec<usize>)> {
    let at = |l: i32| 2 * l.unsigned_abs() as usize + usize::from(l < 0);
    let size: u64 = clauses.iter().map(|c| c.len() as u64 + 1).sum();
    *fuel = fuel.checked_sub(size.saturating_mul(3).saturating_add(vars as u64))?;
    // Per literal, the clauses it stands in, once per position: counted, then laid end to
    // end in one block, not a list a literal (two hundred thousand lists on a large host).
    let mut from: Vec<u32> = vec![0; 2 * (vars + 1) + 1];
    for clause in clauses {
        for &l in clause.iter() {
            from[at(l) + 1] += 1;
        }
    }
    for k in 1..from.len() {
        from[k] += from[k - 1];
    }
    let mut fill = from.clone();
    let mut stands: Vec<u32> = vec![0; from[from.len() - 1] as usize];
    // Per clause, the positions not yet false.
    let mut open: Vec<u32> = Vec::with_capacity(clauses.len());
    for (i, clause) in clauses.iter().enumerate() {
        for &l in clause.iter() {
            let slot = &mut fill[at(l)];
            stands[*slot as usize] = i as u32;
            *slot += 1;
        }
        open.push(clause.len() as u32);
    }
    let mut value = vec![0i8; vars + 1];
    let mut forced: Vec<i32> = vec![];
    let read = |l: i32, value: &[i8]| {
        let v = value[l.unsigned_abs() as usize];
        if l > 0 { v } else { -v }
    };
    // A clause down to one open position gives its literal, unless it already holds.
    let give = |i: usize, value: &mut [i8], forced: &mut Vec<i32>| -> bool {
        match clauses[i].iter().copied().find(|&l| read(l, value) >= 0) {
            None => false,
            Some(l) => {
                if read(l, value) == 0 {
                    value[l.unsigned_abs() as usize] = if l > 0 { 1 } else { -1 };
                    forced.push(l);
                }
                true
            }
        }
    };
    let mut emptied = vec![];
    for (i, &left) in open.iter().enumerate() {
        if left == 0 || (left == 1 && !give(i, &mut value, &mut forced)) {
            emptied.push(i);
            if stop {
                return Some((forced, emptied));
            }
        }
    }
    let mut next = 0;
    while next < forced.len() {
        let gone = -forced[next];
        next += 1;
        for &i in &stands[from[at(gone)] as usize..from[at(gone) + 1] as usize] {
            let i = i as usize;
            open[i] -= 1;
            if open[i] == 0 || (open[i] == 1 && !give(i, &mut value, &mut forced)) {
                emptied.push(i);
                if stop {
                    return Some((forced, emptied));
                }
            }
        }
    }
    Some((forced, emptied))
}
