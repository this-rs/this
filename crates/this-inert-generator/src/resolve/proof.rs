//! The checking side. A scenario is read against the theory as written, never against the
//! clauses; a refutation is replayed by unit propagation that shares no code with the
//! search; what the repairs claim is counted again by routines of their own.
use super::engine::by_size;
use super::*;
use crate::cdcl_open::{Metrics, Options, Witness};

/// Literals a proof may hold.
const PROOF_LITERALS: u64 = 2_000_000;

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
pub(super) fn refute(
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
    if let Some(judged) = harnais(vars, clauses, left, spent) {
        return judged;
    }
    if exhausted(left) || *checks == 0 {
        return None;
    }
    let options = Options {
        seed: 0,
        proof_literals: PROOF_LITERALS,
        branching: by_size(vars, clauses.len()),
    };
    let attempt = cdcl_open::solve(vars, clauses, *left, options).ok()?;
    charge(left, spent, &attempt.metrics);
    let Witness::Refuted {
        lemmas: Some(lemmas),
        ..
    } = attempt.witness
    else {
        return None;
    };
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

fn meets(core: &[usize], taken: &[usize]) -> bool {
    core.iter().any(|g| taken.contains(g))
}

fn holds_one(found: &[Vec<usize>], taken: &[usize]) -> bool {
    found.iter().any(|r| r.iter().all(|g| taken.contains(g)))
}

struct Hunt<'a> {
    cores: &'a [Vec<usize>],
    weights: &'a [u64],
    found: &'a [Vec<usize>],
    best: Option<(u64, Vec<usize>)>,
}

impl Hunt<'_> {
    fn go(&mut self, taken: &mut Vec<usize>, cost: u64, fuel: &mut u64) -> Option<()> {
        *fuel = fuel.checked_sub(1 + self.cores.len() as u64)?;
        // The core fewest members can meet, first: the narrowest branching.
        let open = self
            .cores
            .iter()
            .filter(|core| !meets(core, taken))
            .min_by_key(|core| core.len());
        let Some(core) = open else {
            if !holds_one(self.found, taken) {
                let mut set = taken.clone();
                set.sort_unstable();
                self.best = Some((cost, set));
            }
            return Some(());
        };
        let mut members = core.clone();
        members.sort_unstable_by_key(|&g| (self.weights[g], g));
        for g in members {
            let next = cost + self.weights[g];
            if self.best.as_ref().is_some_and(|(best, _)| next >= *best) {
                break;
            }
            taken.push(g);
            self.go(taken, next, fuel)?;
            taken.pop();
        }
        Some(())
    }
}

/// The cheapest set that takes a member from every core and does not hold all of a repair
/// already found; `Some(None)` when there is none. `None` when `fuel` runs out.
pub(super) fn cheapest_hitting(
    cores: &[Vec<usize>],
    weights: &[u64],
    found: &[Vec<usize>],
    fuel: &mut u64,
) -> Option<Option<Vec<usize>>> {
    let mut hunt = Hunt {
        cores,
        weights,
        found,
        best: None,
    };
    hunt.go(&mut vec![], 0, fuel)?;
    Some(hunt.best.map(|(_, set)| set))
}

/// True when every set that takes a member from every core weighs at least `cost`. Counted
/// apart from [`cheapest_hitting`], with which it shares nothing: core after core in the
/// order given, members in the order given, and no other pruning than the cost itself.
pub(super) fn none_cheaper(
    cores: &[Vec<usize>],
    weights: &[u64],
    cost: u64,
    fuel: &mut u64,
) -> Option<bool> {
    fn walk(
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
            let none = walk(cores, weights, room - weights[g], on, fuel);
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
    walk(cores, weights, cost, &mut vec![false; weights.len()], fuel)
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
        fuel: &mut u64,
    ) -> Option<bool> {
        *fuel = fuel.checked_sub(1 + cores.len() as u64 + found.len() as u64)?;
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
            let none = walk(cores, found, on, fuel);
            on[g] = false;
            if !none? {
                return Some(false);
            }
        }
        Some(true)
    }
    walk(cores, found, &mut vec![false; size], fuel)
}

/// Every literal unit propagation alone forces from the clauses, in the order it finds
/// them; `Some(None)` when it meets a contradiction. A literal found this way holds in
/// every model of the clauses: the search has no say in it. `None` when `fuel` runs out.
pub(super) fn propagated(
    vars: usize,
    clauses: &[&Vec<i32>],
    fuel: &mut u64,
) -> Option<Option<Vec<i32>>> {
    let at = |l: i32| 2 * l.unsigned_abs() as usize + usize::from(l < 0);
    let size: u64 = clauses.iter().map(|c| c.len() as u64 + 1).sum();
    *fuel = fuel.checked_sub(size.saturating_mul(3).saturating_add(vars as u64))?;
    // Per literal, the clauses it stands in, once per position.
    let mut stands: Vec<Vec<u32>> = vec![vec![]; 2 * (vars + 1)];
    // Per clause, the positions not yet false.
    let mut open: Vec<u32> = Vec::with_capacity(clauses.len());
    for (i, clause) in clauses.iter().enumerate() {
        for &l in clause.iter() {
            stands[at(l)].push(i as u32);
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
    for (i, &left) in open.iter().enumerate() {
        if left == 0 || (left == 1 && !give(i, &mut value, &mut forced)) {
            return Some(None);
        }
    }
    let mut next = 0;
    while next < forced.len() {
        let gone = -forced[next];
        next += 1;
        for &i in &stands[at(gone)] {
            let i = i as usize;
            open[i] -= 1;
            if open[i] == 0 || (open[i] == 1 && !give(i, &mut value, &mut forced)) {
                return Some(None);
            }
        }
    }
    Some(Some(forced))
}
