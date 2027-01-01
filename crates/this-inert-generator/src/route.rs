//! The lab's route behind the Harnais's proof boundary, in the order the lab runs it: a
//! matching argument, a parity argument, then search.
//!
//! Every stage only proposes a witness. The Harnais checks it without calling any of this
//! code, and a stage whose witness does not pass abstains: the next one is tried. Nothing
//! here is a verdict, and nothing here bounds its input — [`Route::propose`] refuses what
//! the Harnais would refuse before doing any work.
use crate::cdcl_open::{self, Branching, Budget, Metrics, Options, Vivify};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use this_harness::constraint_proof::{Checked, Cnf, Producer, Witness, verify_witness};

/// Widest exclusive-or constraint the parity stage reads from the clauses.
const WIDEST_PARITY: usize = 6;

/// The stage that settled a call.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rule {
    /// The clauses are a placement: a matching is a model, a Hall violation a refutation.
    Matching,
    /// The exclusive-or constraints among the clauses sum to `0 = 1`.
    Parity,
    /// The open solver found a model or a refutation within the conflict budget.
    Search,
}

/// The route as a producer for `check_trial` and `CnfTrialTool`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Route {
    /// How the search stage decides. Inputs of the boundary are small: lookahead.
    pub branching: Branching,
}

impl Default for Route {
    fn default() -> Self {
        Self {
            branching: Branching::Lookahead { width: 16 },
        }
    }
}

#[derive(Debug)]
pub struct VerifiedSolve {
    /// Issued by the Harnais's checker, never by a stage.
    pub verdict: Checked,
    /// The stage whose witness passed, when one did.
    pub rule: Option<Rule>,
    /// Work of the search stage; zero when an earlier stage settled the call.
    pub metrics: Metrics,
}

/// The route with its default search rule. Same limits as the bounded kernel's adapter.
pub fn solve_verified(cnf: &Cnf, conflicts: u32) -> VerifiedSolve {
    Route::default().solve_verified(cnf, conflicts)
}

impl Route {
    pub fn solve_verified(&self, cnf: &Cnf, conflicts: u32) -> VerifiedSolve {
        let absent = |verdict| VerifiedSolve {
            verdict,
            rule: None,
            metrics: Metrics::default(),
        };
        if conflicts > 100_000 {
            return absent(Checked::InvalidRequest);
        }
        let request = verify_witness(cnf, Witness::Unknown);
        if request != Checked::Unknown || conflicts == 0 {
            return absent(request);
        }
        let (witness, rule, metrics) = self.attempt(cnf, conflicts);
        let verdict = verify_witness(cnf, witness);
        VerifiedSolve {
            verdict,
            rule: settled(verdict).then_some(rule),
            metrics,
        }
    }

    /// The witness of the first stage the Harnais accepts, else whatever the search found.
    /// The request has been admitted by the Harnais.
    fn attempt(&self, cnf: &Cnf, conflicts: u32) -> (Witness, Rule, Metrics) {
        type Stage = fn(&Cnf) -> Option<Witness>;
        let stages: [(Rule, Stage); 2] = [(Rule::Matching, matching), (Rule::Parity, parity)];
        for (rule, stage) in stages {
            if let Some(witness) = stage(cnf) {
                if settled(verify_witness(cnf, witness.clone())) {
                    return (witness, rule, Metrics::default());
                }
            }
        }
        let (witness, metrics) = search(cnf, conflicts, self.branching);
        (witness, Rule::Search, metrics)
    }
}

fn settled(verdict: Checked) -> bool {
    matches!(verdict, Checked::Satisfiable | Checked::Unsatisfiable)
}

impl Producer for Route {
    fn propose(&self, cnf: &Cnf, conflicts: u32) -> Witness {
        if conflicts == 0
            || conflicts > 100_000
            || verify_witness(cnf, Witness::Unknown) != Checked::Unknown
        {
            return Witness::Unknown;
        }
        self.attempt(cnf, conflicts).0
    }
}

/// The open solver under the limits of the bounded kernel's adapter.
pub fn search(cnf: &Cnf, conflicts: u32, branching: Branching) -> (Witness, Metrics) {
    let budget = Budget {
        conflicts: u64::from(conflicts),
        decisions: 150_000,
        propagations: 500_000,
        steps: 100_000_000,
    };
    let options = Options {
        seed: 0,
        proof_literals: 750_000,
        branching,
        vivify: Vivify::Adaptive,
        probe: false,
        detect_xors: false,
    };
    let Ok(attempt) = cdcl_open::solve(cnf.vars, &cnf.clauses, budget, options) else {
        return (Witness::Unknown, Metrics::default());
    };
    let witness = match attempt.witness {
        cdcl_open::Witness::Model(bits) => Witness::Model(bits),
        cdcl_open::Witness::Refuted {
            core,
            lemmas: Some(lemmas),
        } if core.is_empty() => Witness::RupAdditionsV1(lemmas),
        _ => Witness::Unknown,
    };
    (witness, attempt.metrics)
}

fn var(l: i32) -> usize {
    l.unsigned_abs() as usize
}

/// A placement read off the clauses, and its answer: every clause of three literals or
/// more is an item to place, every variable is one literal of one item, and every other
/// clause forbids two literals: of two items, in groups where all exclude each other — the
/// places — or of one item, which then takes one place at most. A matching of the items into the places is a model; without one, the items that
/// cannot fit and the places open to them are a Hall violation.
pub fn matching(cnf: &Cnf) -> Option<Witness> {
    let n = cnf.vars;
    // Each distinct clause once, with the index of its first copy.
    let mut rows: BTreeMap<Vec<i32>, u32> = BTreeMap::new();
    for (i, clause) in cnf.clauses.iter().enumerate() {
        let mut row = clause.clone();
        row.sort_unstable();
        let strange = |l: &i32| *l == 0 || var(*l) > n;
        if row.is_empty() || row.windows(2).any(|w| w[0] == w[1]) || row.iter().any(strange) {
            return None;
        }
        rows.entry(row).or_insert(i as u32);
    }
    let items: Vec<(&Vec<i32>, u32)> = rows
        .iter()
        .filter(|(row, _)| row.len() >= 3)
        .map(|(row, &at)| (row, at))
        .collect();
    let mut item: BTreeMap<i32, usize> = BTreeMap::new();
    let mut variables = BTreeSet::new();
    for (i, (row, _)) in items.iter().enumerate() {
        for &l in row.iter() {
            item.insert(l, i);
            variables.insert(var(l));
        }
    }
    // Every variable is one literal of one item.
    let literals: usize = items.iter().map(|(row, _)| row.len()).sum();
    if items.is_empty() || literals != n || variables.len() != n {
        return None;
    }
    let mut excluded: BTreeMap<i32, BTreeSet<i32>> =
        item.keys().map(|&l| (l, BTreeSet::new())).collect();
    for row in rows.keys().filter(|row| row.len() < 3) {
        let [a, b] = row[..] else {
            return None;
        };
        let (a, b) = (-a, -b);
        let (i, j) = item.get(&a).zip(item.get(&b))?;
        if i == j {
            // An item in one place at most: a matching never puts it in two, and a Hall
            // violation does without.
            continue;
        }
        excluded.get_mut(&a)?.insert(b);
        excluded.get_mut(&b)?.insert(a);
    }
    // The places: every literal with the ones it excludes, all excluding each other.
    let mut loose: BTreeSet<i32> = item.keys().copied().collect();
    let mut places: Vec<BTreeSet<i32>> = vec![];
    while let Some(&x) = loose.first() {
        let mut place = excluded[&x].clone();
        place.insert(x);
        let clique = place.iter().all(|y| {
            let mut others = place.clone();
            others.remove(y);
            excluded[y] == others
        });
        if !clique || !place.is_subset(&loose) {
            return None;
        }
        loose.retain(|l| !place.contains(l));
        places.push(place);
    }
    let owner: BTreeMap<i32, usize> = places
        .iter()
        .enumerate()
        .flat_map(|(j, place)| place.iter().map(move |&l| (l, j)))
        .collect();
    // For each item, the literal it has in each place open to it.
    let open: Vec<BTreeMap<usize, i32>> = items
        .iter()
        .map(|(row, _)| row.iter().map(|&l| (owner[&l], l)).collect())
        .collect();
    let mut taken: BTreeMap<usize, usize> = BTreeMap::new();
    for i in 0..items.len() {
        augment(i, &open, &mut taken, &mut BTreeSet::new());
    }
    if taken.len() == items.len() {
        let chosen: BTreeSet<i32> = taken.iter().map(|(j, &i)| open[i][j]).collect();
        let model = (1..=n as i32)
            .map(|v| chosen.contains(&v) || (item.contains_key(&-v) && !chosen.contains(&-v)))
            .collect();
        return Some(Witness::Model(model));
    }
    // The items left out, the places they reach, and the items already there: more items
    // than places.
    let placed: BTreeSet<usize> = taken.values().copied().collect();
    let mut left: BTreeSet<usize> = (0..items.len()).filter(|i| !placed.contains(i)).collect();
    let mut right: BTreeSet<usize> = BTreeSet::new();
    let mut queue: VecDeque<usize> = left.iter().copied().collect();
    while let Some(i) = queue.pop_front() {
        for &j in open[i].keys() {
            if right.insert(j) {
                if let Some(&holder) = taken.get(&j) {
                    if left.insert(holder) {
                        queue.push_back(holder);
                    }
                }
            }
        }
    }
    let needed: BTreeSet<i32> = left
        .iter()
        .flat_map(|&i| items[i].0.iter().copied())
        .collect();
    Some(Witness::HallV1 {
        items: left.iter().map(|&i| items[i].1).collect(),
        places: right
            .iter()
            .map(|&j| places[j].intersection(&needed).copied().collect())
            .collect(),
    })
}

/// One more item placed, moving the items in its way to another of their places.
fn augment(
    i: usize,
    open: &[BTreeMap<usize, i32>],
    taken: &mut BTreeMap<usize, usize>,
    seen: &mut BTreeSet<usize>,
) -> bool {
    for &j in open[i].keys() {
        if !seen.insert(j) {
            continue;
        }
        let free = match taken.get(&j).copied() {
            None => true,
            Some(holder) => augment(holder, open, taken, seen),
        };
        if free {
            taken.insert(j, i);
            return true;
        }
    }
    false
}

/// The exclusive-or constraints written among the clauses — all the clauses of one parity
/// over a set of variables, a fact being a constraint over one — and, when elimination
/// finds some that sum to `0 = 1`, the groups of clauses that state them.
pub fn parity(cnf: &Cnf) -> Option<Witness> {
    let n = cnf.vars;
    // Per set of variables: the clauses over exactly these, by which of them are positive.
    let mut written: BTreeMap<u128, BTreeMap<u32, u32>> = BTreeMap::new();
    for (i, clause) in cnf.clauses.iter().enumerate() {
        if clause.is_empty()
            || clause.len() > WIDEST_PARITY
            || clause.iter().any(|&l| l == 0 || var(l) > n || var(l) > 127)
        {
            continue;
        }
        let set = clause.iter().fold(0u128, |m, &l| m | 1 << var(l));
        if set.count_ones() as usize != clause.len() {
            continue;
        }
        let positive = clause.iter().filter(|&&l| l > 0).fold(0u32, |m, &l| {
            m | 1 << (set & ((1u128 << var(l)) - 1)).count_ones()
        });
        written
            .entry(set)
            .or_default()
            .entry(positive)
            .or_insert(i as u32);
    }
    // (variables, whether an odd number of them is true, the clauses that say so)
    let mut constraints: Vec<(u128, bool, Vec<u32>)> = vec![];
    for (&set, signs) in &written {
        let k = set.count_ones();
        for odd_positives in [false, true] {
            let class: Vec<u32> = signs
                .iter()
                .filter(|(positive, _)| (positive.count_ones() % 2 == 1) == odd_positives)
                .map(|(_, &at)| at)
                .collect();
            if class.len() == 1 << (k - 1) {
                // A clause forbids the assignment that makes all its literals false.
                constraints.push((set, (k % 2 == 0) ^ odd_positives, class));
            }
        }
    }
    // Elimination, each row carrying the constraints it is the sum of, one bit each.
    let words = constraints.len().div_ceil(64);
    let mut basis: BTreeMap<u32, (u128, bool, Vec<u64>)> = BTreeMap::new();
    for (i, &(set, odd, _)) in constraints.iter().enumerate() {
        let (mut left, mut right, mut summed) = (set, odd, vec![0u64; words]);
        summed[i / 64] |= 1 << (i % 64);
        while left != 0 {
            let lead = 127 - left.leading_zeros();
            let Some((set, odd, parts)) = basis.get(&lead) else {
                break;
            };
            left ^= set;
            right ^= odd;
            for (word, part) in summed.iter_mut().zip(parts) {
                *word ^= part;
            }
        }
        if left != 0 {
            basis.insert(127 - left.leading_zeros(), (left, right, summed));
        } else if right {
            let groups = (0..constraints.len())
                .filter(|j| summed[j / 64] >> (j % 64) & 1 == 1)
                .map(|j| constraints[j].2.clone())
                .collect();
            return Some(Witness::ParityV1(groups));
        }
    }
    None
}

#[cfg(test)]
mod tests;
