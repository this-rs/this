//! The search side: every statement and rule compiled to clauses behind a selector of its
//! own, in one incremental solver. Whatever it finds is a proposal: [`super::proof`] decides.
use super::proof;
use super::rotation::Rotation;
use super::*;
use crate::cdcl_open::{Branching, Metrics, Options, Solver, Witness};
use std::collections::BTreeSet;

/// `at most 1` is written pairwise up to this many literals: no extra variable.
pub(super) const PAIRWISE: usize = 6;
/// Up to this size a hard problem is searched by lookahead once activity has had a first
/// slice of conflicts: each solves quickly what the other may not.
const LOOKAHEAD_VARS: usize = 256;
const LOOKAHEAD_CLAUSES: usize = 4_096;
const FIRST_SLICE: u64 = 2_000;
/// Rounds of hitting set, search and new conflict a call goes through for its repairs: as
/// many conflicts at most, and the counting routines go no deeper.
const REPAIR_ROUNDS: usize = 512;

/// Statements read again, per statement of the set, to find from one scenario the ones
/// that show its neighbours to be needed ([`Engine::turn`]).
const TURNS: u64 = 64;

/// Statements tried one by one from which the neighbours of a scenario are looked at:
/// among fewer, a search each costs less. The tests look around from two, so that the small
/// theories they read against every scenario go that way too.
const LONG: usize = if cfg!(test) { 2 } else { 8 };

/// Conflicts found from which the others apart from them are looked for in the same round.
const SEVERAL: usize = 3;

#[cfg(test)]
thread_local! {
    /// How many times what is firm was read for all it rules out, for the tests.
    pub(super) static PASSES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    /// Searches asked of the solver, for the tests.
    pub(super) static SEARCHES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Assumptions found alone against what is firm before all of them are looked for at once.
const LONE: usize = 3;

/// Assumptions and abandonable rules from which what is firm is read once for all it rules
/// out ([`Engine::ruled_out`]).
const MANY: usize = 32;

pub(super) fn by_size(vars: usize, clauses: usize) -> Branching {
    if vars <= LOOKAHEAD_VARS && clauses <= LOOKAHEAD_CLAUSES {
        Branching::Lookahead { width: 16 }
    } else {
        Branching::Activity
    }
}

enum Found {
    Model(Scenario),
    /// The items of the theory that cannot hold together (with the extra literal, if any).
    Refuted(Vec<usize>),
    Unknown,
}

pub(super) struct Engine<'t> {
    t: &'t Theory,
    vars: usize,
    claim: Vec<i32>,
    pick: Vec<Vec<i32>>,
    /// The claim or the value each of the first variables stands for.
    atoms: Vec<Atom>,
    /// The clauses of each item of the theory, in the theory's order.
    groups: Vec<Vec<Vec<i32>>>,
    selectors: Vec<i32>,
    /// The first selector: the selectors are the variables after the atoms, in the order
    /// of the items.
    first_selector: i32,
    firm: Vec<usize>,
    soft: Vec<usize>,
    solver: Solver,
    branching: Branching,
    small: bool,
    switched: bool,
    /// The solver refused its clauses: every search is unknown.
    dead: bool,
    /// The solver holds the clauses: the first search loads them.
    loaded: bool,
    limits: Limits,
    left: Budget,
    checks: u64,
    spent: u64,
    strict: bool,
}

fn fresh(vars: &mut usize) -> i32 {
    *vars += 1;
    *vars as i32
}

/// At most `k` of `lits` hold: nothing, facts, pairs, or a sequential counter.
fn at_most(vars: &mut usize, lits: &[i32], k: usize, out: &mut Vec<Vec<i32>>) {
    let n = lits.len();
    if k >= n {
        return;
    }
    if k == 0 {
        out.extend(lits.iter().map(|&l| vec![-l]));
        return;
    }
    if k == 1 && n <= PAIRWISE {
        for a in 0..n {
            for b in a + 1..n {
                out.push(vec![-lits[a], -lits[b]]);
            }
        }
        return;
    }
    // s[i][j]: at least j + 1 of the first i + 1 literals hold.
    let s: Vec<Vec<i32>> = (0..n - 1)
        .map(|_| (0..k).map(|_| fresh(vars)).collect())
        .collect();
    out.push(vec![-lits[0], s[0][0]]);
    out.extend(s[0][1..].iter().map(|&beyond| vec![-beyond]));
    for i in 1..n - 1 {
        out.push(vec![-lits[i], s[i][0]]);
        out.push(vec![-s[i - 1][0], s[i][0]]);
        for j in 1..k {
            out.push(vec![-lits[i], -s[i - 1][j - 1], s[i][j]]);
            out.push(vec![-s[i - 1][j], s[i][j]]);
        }
        out.push(vec![-lits[i], -s[i - 1][k - 1]]);
    }
    out.push(vec![-lits[n - 1], -s[n - 2][k - 1]]);
}

impl<'t> Engine<'t> {
    pub(super) fn new(t: &'t Theory, limits: Limits) -> Self {
        let mut engine = Self::over(t, limits, |_| true);
        engine.load();
        engine
    }

    /// An engine that knows only the items to `read`, and has not loaded its solver: the
    /// first search does. What unit propagation settles needs none.
    pub(super) fn over(t: &'t Theory, limits: Limits, read: impl Fn(usize) -> bool) -> Self {
        let mut vars = 0usize;
        let claim: Vec<i32> = t.claims.iter().map(|_| fresh(&mut vars)).collect();
        let pick: Vec<Vec<i32>> = t
            .choices
            .iter()
            .map(|c| c.values.iter().map(|_| fresh(&mut vars)).collect())
            .collect();
        let claims = (0..t.claims.len() as u32).map(Atom::Claim);
        let values = t.choices.iter().enumerate().flat_map(|(c, choice)| {
            (0..choice.values.len() as u32).map(move |j| Atom::Pick(c as u32, j))
        });
        let atoms: Vec<Atom> = claims.chain(values).collect();
        let mut engine = Engine {
            t,
            vars,
            claim,
            pick,
            atoms,
            groups: vec![],
            selectors: vec![],
            first_selector: 0,
            firm: vec![],
            soft: vec![],
            solver: Solver::new(Options::default()),
            branching: Branching::Activity,
            small: false,
            switched: false,
            dead: false,
            loaded: false,
            limits,
            left: limits.search,
            checks: limits.checks,
            spent: 0,
            strict: false,
        };
        for (i, item) in t.items.iter().enumerate() {
            let clauses = match read(i) {
                true => engine.encode(&item.what),
                false => vec![],
            };
            engine.groups.push(clauses);
            match item.trust {
                None => engine.firm.push(i),
                Some(_) => engine.soft.push(i),
            }
        }
        engine.first_selector = engine.vars as i32 + 1;
        for _ in 0..engine.groups.len() {
            let s = fresh(&mut engine.vars);
            engine.selectors.push(s);
        }
        let clauses = engine.groups.iter().map(Vec::len).sum();
        engine.small = by_size(engine.vars, clauses) != Branching::Activity;
        engine
    }

    fn code(&self, l: Lit) -> i32 {
        let v = match l.atom {
            Atom::Claim(i) => self.claim[i as usize],
            Atom::Pick(c, j) => self.pick[c as usize][j as usize],
        };
        if l.holds { v } else { -v }
    }

    fn codes(&self, of: &[Lit]) -> Vec<i32> {
        of.iter().map(|&l| self.code(l)).collect()
    }

    fn encode(&mut self, what: &What) -> Vec<Vec<i32>> {
        let mut out = vec![];
        match what {
            What::Statement { lit, .. } => out.push(vec![self.code(*lit)]),
            What::Domain(c) => {
                let values = self.pick[*c as usize].clone();
                at_most(&mut self.vars, &values, 1, &mut out);
                out.push(values);
            }
            What::Rule { body, .. } => match body {
                Body::If { when, then, any } => {
                    let unless: Vec<i32> = when.iter().map(|&l| -self.code(l)).collect();
                    if *any {
                        let mut clause = unless;
                        clause.extend(self.codes(then));
                        out.push(clause);
                    } else {
                        for &l in then {
                            let mut clause = unless.clone();
                            clause.push(self.code(l));
                            out.push(clause);
                        }
                    }
                }
                Body::Never(of) => out.push(of.iter().map(|&l| -self.code(l)).collect()),
                Body::Any(of) => out.push(self.codes(of)),
                Body::Count { min, max, of } => {
                    let lits = self.codes(of);
                    let n = lits.len();
                    if *min > n {
                        // More than there are: the rule can never hold.
                        out.push(vec![]);
                    } else if *min == 1 {
                        out.push(lits.clone());
                    } else if *min > 1 {
                        let not: Vec<i32> = lits.iter().map(|l| -l).collect();
                        at_most(&mut self.vars, &not, n - min, &mut out);
                    }
                    at_most(&mut self.vars, &lits, *max, &mut out);
                }
            },
        }
        out
    }

    /// A fresh solver holding every item, each behind its selector.
    fn load(&mut self) {
        let mut s = Solver::new(Options {
            seed: 0,
            proof_literals: 0,
            branching: self.branching,
            vivify: true,
            detect_xors: false,
        });
        let mut ok = s.reserve(self.vars).is_ok();
        let mut guarded: Vec<i32> = vec![];
        for (g, group) in self.groups.iter().enumerate() {
            for clause in group {
                guarded.clear();
                guarded.extend(clause);
                guarded.push(-self.selectors[g]);
                ok &= s.add_clause(&guarded).is_ok();
            }
        }
        // The searches of one answer ask the same items a few apart.
        s.keep_assumptions(true);
        self.dead = !ok;
        self.loaded = true;
        self.solver = s;
    }

    /// The item a selector stands for, when the literal is one.
    fn group_of(&self, selector: i32) -> Option<usize> {
        let at = usize::try_from(selector - self.first_selector).ok()?;
        (at < self.groups.len()).then_some(at)
    }

    fn charge(&mut self, m: &Metrics) {
        proof::charge(&mut self.left, &mut self.spent, m);
    }

    fn exhausted(&self) -> bool {
        self.dead || proof::exhausted(&self.left)
    }

    /// Room left for at least a quarter of the work of a call: what proofs are kept for.
    fn roomy(&self) -> bool {
        let (l, b) = (&self.left, &self.limits.search);
        !self.dead
            && l.conflicts > b.conflicts / 4
            && l.decisions > b.decisions / 4
            && l.propagations > b.propagations / 4
            && l.steps > b.steps / 4
    }

    /// Can the items of `active` hold together, with `extra` when given?
    fn search(&mut self, active: &[usize], extra: Option<Lit>) -> Found {
        self.search_under(&[], active, extra)
    }

    /// The same under literals that are certain whatever is active: a refutation that rests
    /// on them names items only.
    fn search_under(&mut self, given: &[i32], active: &[usize], extra: Option<Lit>) -> Found {
        if !self.loaded {
            self.load();
        }
        #[cfg(test)]
        SEARCHES.with(|searches| searches.set(searches.get() + 1));
        loop {
            if self.exhausted() {
                return Found::Unknown;
            }
            // What is certain, the items in their order, then the literal in question: two
            // searches share a prefix of assumptions, which the solver keeps on its trail.
            let mut assumptions: Vec<i32> = given.to_vec();
            assumptions.extend(active.iter().map(|&g| self.selectors[g]));
            assumptions.extend(extra.map(|l| self.code(l)));
            let mut budget = self.left;
            if self.small && !self.switched && !self.strict {
                budget.conflicts = budget.conflicts.min(FIRST_SLICE);
            }
            let Ok(attempt) = self
                .solver
                .solve_for_theory(&assumptions, budget, self.strict)
            else {
                self.dead = true;
                return Found::Unknown;
            };
            self.charge(&attempt.metrics);
            match attempt.witness {
                Witness::Model(bits) => return Found::Model(self.read(&bits)),
                Witness::Refuted { core, .. } => {
                    let mut groups: Vec<usize> =
                        core.iter().filter_map(|&s| self.group_of(s)).collect();
                    groups.sort_unstable();
                    groups.dedup();
                    // Every clause is behind a selector: only items can be refuted.
                    if groups.is_empty() {
                        return Found::Unknown;
                    }
                    return Found::Refuted(groups);
                }
                Witness::Unknown if self.strict => {
                    self.dead = true;
                    return Found::Unknown;
                }
                Witness::Unknown if self.small && !self.switched => {
                    self.switched = true;
                    self.branching = Branching::Lookahead { width: 16 };
                    self.load();
                }
                Witness::Unknown => return Found::Unknown,
            }
        }
    }

    fn read(&self, bits: &[bool]) -> Scenario {
        let on = |v: &i32| bits.get(*v as usize - 1).copied().unwrap_or(false);
        Scenario {
            claims: self.claim.iter().map(on).collect(),
            picks: self
                .pick
                .iter()
                .map(|vs| vs.iter().map(on).collect())
                .collect(),
        }
    }

    /// The scenario is one of `active` with `extra`: every item accepts it as written.
    fn accepted(&self, s: &Scenario, active: &[usize], extra: Option<Lit>) -> bool {
        active.iter().all(|&g| proof::holds(self.t, g, s)) && extra.is_none_or(|l| s.holds(l))
    }

    /// The clauses of some items, with `extra` as a fact, variables numbered from 1 in
    /// order of appearance.
    pub(super) fn clauses_of(&self, set: &[usize], extra: Option<Lit>) -> (usize, Vec<Vec<i32>>) {
        let mut number: BTreeMap<u32, i32> = BTreeMap::new();
        let mut clauses = vec![];
        let unit = extra.map(|l| vec![self.code(l)]);
        let groups = set.iter().flat_map(|&g| self.groups[g].iter());
        for clause in groups.chain(unit.iter()) {
            let mut renamed = Vec::with_capacity(clause.len());
            for &l in clause {
                let next = number.len() as i32 + 1;
                let v = *number.entry(l.unsigned_abs()).or_insert(next);
                renamed.push(if l > 0 { v } else { -v });
            }
            clauses.push(renamed);
        }
        (number.len(), clauses)
    }

    /// Check that the items' clauses, with `extra`, have no model, by a checker that shares
    /// no code with the search.
    fn certify(&mut self, set: &[usize], extra: Option<Lit>) -> Option<Checker> {
        let (vars, clauses) = self.clauses_of(set, extra);
        proof::refute_with_budget(
            self.strict,
            vars,
            &clauses,
            &mut self.left,
            &mut self.checks,
            &mut self.spent,
        )
    }

    /// Drop from a refuted set every item it does not need, while room is left for the
    /// proof. An item is kept only on a scenario that the others accept without it.
    fn shrink(&mut self, mut set: Vec<usize>, extra: Option<Lit>) -> (Vec<usize>, bool) {
        // In a theory too large for a trial to be cheap, the trials are made apart.
        if !self.small && !self.strict {
            if let Some(shrunk) = self.shrink_apart(&set, extra) {
                return shrunk;
            }
        }
        let mut order = set.clone();
        order.sort_unstable_by_key(|&g| std::cmp::Reverse(g));
        let mut smallest = true;
        let (mut rotation, mut shown) = (None, vec![]);
        for g in order {
            // A neighbour of a scenario already found shows that the set needs it.
            if !set.contains(&g) || shown.get(g) == Some(&true) {
                continue;
            }
            if !self.roomy() {
                smallest = false;
                break;
            }
            let trial: Vec<usize> = set.iter().copied().filter(|&h| h != g).collect();
            match self.search(&trial, extra) {
                Found::Refuted(core) => {
                    set = core;
                    rotation = None;
                }
                Found::Model(s) if self.accepted(&s, &trial, extra) => {
                    if set.len() >= LONG {
                        self.turn(&mut rotation, &set, &s, g, extra, &mut shown);
                    }
                }
                _ => smallest = false,
            }
        }
        (set, smallest)
    }

    /// From a scenario that every item of `scope` accepts but `item`, mark in `shown` the
    /// other items of the scope that a neighbouring scenario shows to be needed as well
    /// ([`Rotation::around`]): no search is asked for those. The work is counted with the
    /// checks, and bounded by the size of the scope. Among fewer than [`LONG`] items tried
    /// one by one, a search each costs less than looking around: the callers do not ask.
    fn turn(
        &mut self,
        rotation: &mut Option<Rotation<'t>>,
        scope: &[usize],
        s: &Scenario,
        item: usize,
        keep: Option<Lit>,
        shown: &mut Vec<bool>,
    ) {
        if self.strict {
            return;
        }
        let t = self.t;
        if shown.is_empty() {
            shown.resize(t.items.len(), false);
        }
        let rotation = rotation.get_or_insert_with(|| Rotation::over(t, scope));
        let allowed = self.checks.min(
            (scope.len() as u64)
                .saturating_mul(TURNS)
                .saturating_add(TURNS),
        );
        let mut fuel = allowed;
        rotation.around(s, item, keep, shown, &mut fuel);
        self.checks -= allowed - fuel;
    }

    /// [`Engine::shrink`] on a solver of its own, which holds the clauses of the set and no
    /// other. Whether some items of the set hold together depends on their clauses alone;
    /// asked of the solver of the whole theory, each trial decides every variable of the
    /// theory to say so. Here a trial costs what the set weighs. `None` when that solver
    /// cannot be made.
    fn shrink_apart(&mut self, set: &[usize], extra: Option<Lit>) -> Option<(Vec<usize>, bool)> {
        // Variables numbered from 1 in order of appearance, then one selector an item.
        let mut number: BTreeMap<u32, i32> = BTreeMap::new();
        let mut renamed = |l: i32| {
            let next = number.len() as i32 + 1;
            let v = *number.entry(l.unsigned_abs()).or_insert(next);
            if l > 0 { v } else { -v }
        };
        let mut clauses: Vec<(usize, Vec<i32>)> = vec![];
        for (at, &g) in set.iter().enumerate() {
            for clause in &self.groups[g] {
                clauses.push((at, clause.iter().map(|&l| renamed(l)).collect()));
            }
        }
        let supposed = extra.map(|l| renamed(self.code(l)));
        let vars = number.len();
        let mut solver = Solver::new(Options {
            seed: 0,
            proof_literals: 0,
            branching: Branching::Activity,
            vivify: true,
            detect_xors: false,
        });
        solver.keep_assumptions(true);
        solver.reserve(vars + set.len()).ok()?;
        for (at, mut clause) in clauses {
            clause.push(-((vars + at + 1) as i32));
            solver.add_clause(&clause).ok()?;
        }
        // Positions in `set`, tried from the last stated to the first, as `shrink` does.
        let mut kept: Vec<usize> = (0..set.len()).collect();
        let mut order = kept.clone();
        order.sort_unstable_by_key(|&at| std::cmp::Reverse(set[at]));
        let mut smallest = true;
        let (mut rotation, mut shown) = (None, vec![]);
        for at in order {
            // A neighbour of a scenario already found shows that the set needs it.
            if !kept.contains(&at) || shown.get(set[at]) == Some(&true) {
                continue;
            }
            if !self.roomy() {
                smallest = false;
                break;
            }
            let trial: Vec<usize> = kept.iter().copied().filter(|&h| h != at).collect();
            let mut assumptions: Vec<i32> = trial.iter().map(|&h| (vars + h + 1) as i32).collect();
            assumptions.extend(supposed);
            #[cfg(test)]
            SEARCHES.with(|searches| searches.set(searches.get() + 1));
            let Ok(attempt) = solver.solve(&assumptions, self.left) else {
                smallest = false;
                continue;
            };
            self.charge(&attempt.metrics);
            match attempt.witness {
                Witness::Refuted { core, .. } => {
                    let mut needed: Vec<usize> = core
                        .iter()
                        .filter(|&&s| s > vars as i32)
                        .map(|&s| s as usize - vars - 1)
                        .collect();
                    needed.sort_unstable();
                    needed.dedup();
                    // Only items can be refuted: a core without one decides nothing.
                    if needed.is_empty() {
                        smallest = false;
                    } else {
                        kept = needed;
                        rotation = None;
                    }
                }
                Witness::Model(bits) => {
                    // A scenario of the whole theory: what the set does not mention is
                    // false, and the items of the trial are checked on it as written.
                    let mut whole = vec![false; self.vars];
                    for (&old, &new) in &number {
                        whole[old as usize - 1] = bits[new as usize - 1];
                    }
                    let items: Vec<usize> = trial.iter().map(|&h| set[h]).collect();
                    let scenario = self.read(&whole);
                    if self.accepted(&scenario, &items, extra) {
                        if kept.len() >= LONG {
                            let scope: Vec<usize> = kept.iter().map(|&h| set[h]).collect();
                            self.turn(&mut rotation, &scope, &scenario, set[at], extra, &mut shown);
                        }
                    } else {
                        smallest = false;
                    }
                }
                Witness::Unknown => smallest = false,
            }
        }
        Some((kept.into_iter().map(|at| set[at]).collect(), smallest))
    }

    /// Which parts of the host do not hold together on their own, read on this one engine
    /// over the whole host: `part_of` gives the part of each item. Parts the limits leave
    /// unsettled come second. `None` when the propagation alone does not fit the limits.
    ///
    /// Most parts of a host are settled without a search. Unit propagation over every
    /// clause at once names the parts it empties a clause of. The scenario it leaves is
    /// then finished in two plain ways, every claim it does not force left out, or in; a
    /// part whose items all accept one of the two, each read as written, holds together.
    /// Only what is left is searched, and a refutation names one more part, until a
    /// scenario holds all of it.
    ///
    /// `certain` gives the claims that are certain, each with what it is, and an item of no
    /// part is one that says nothing else: it is not read here. The claims are set before
    /// the propagation and first in each search, so that nothing one part says of them
    /// reaches another: a clause left without room, or a refutation, is of the part that
    /// goes against them.
    pub(super) fn torn_parts(
        &mut self,
        part_of: &[Option<u32>],
        certain: &[(u32, bool)],
    ) -> Option<(BTreeSet<u32>, BTreeSet<u32>)> {
        let given: Vec<Vec<i32>> = certain
            .iter()
            .map(|&(claim, holds)| match holds {
                true => vec![self.claim[claim as usize]],
                false => vec![-self.claim[claim as usize]],
            })
            .collect();
        let mut owner: Vec<Option<u32>> = vec![None; given.len()];
        let mut clauses: Vec<&Vec<i32>> = given.iter().collect();
        for (group, part) in self.groups.iter().zip(part_of) {
            if part.is_some() {
                owner.extend(group.iter().map(|_| *part));
                clauses.extend(group);
            }
        }
        let (forced, emptied) = proof::emptied(self.vars, &clauses, &mut self.checks)?;
        // Per part: not settled yet, or settled one way or the other.
        const LEFT: u8 = 0;
        const TORN: u8 = 1;
        const HOLDS: u8 = 2;
        let parts = part_of
            .iter()
            .flatten()
            .max()
            .map_or(0, |&last| last as usize + 1);
        let mut state = vec![LEFT; parts];
        for at in emptied {
            if let Some(part) = owner[at] {
                state[part as usize] = TORN;
            }
        }
        // Reading every item twice is what this costs at most.
        let cost = 2 * clauses
            .iter()
            .map(|clause| clause.len() as u64 + 1)
            .sum::<u64>();
        if let Some(left) = self.checks.checked_sub(cost) {
            self.checks = left;
            for rest in [false, true] {
                let scenario = self.finished(&forced, rest);
                let mut accepts = vec![true; parts];
                for (g, part) in part_of.iter().enumerate() {
                    if let Some(part) = part.map(|part| part as usize) {
                        accepts[part] = accepts[part]
                            && state[part] == LEFT
                            && proof::holds(self.t, g, &scenario);
                    }
                }
                // Only a part still left can accept: one already settled does not.
                for (state, accepts) in state.iter_mut().zip(accepts) {
                    if accepts {
                        *state = HOLDS;
                    }
                }
            }
        }
        // What is left: searched together, one refutation a part.
        let left = |g: usize| part_of[g].is_some_and(|part| state[part as usize] == LEFT);
        let mut active: Vec<usize> = (0..self.groups.len()).filter(|&g| left(g)).collect();
        if !self.loaded {
            for g in (0..self.groups.len()).filter(|&g| !left(g)) {
                self.groups[g].clear();
            }
        }
        let named: BTreeSet<i32> = active
            .iter()
            .flat_map(|&g| self.groups[g].iter().flatten().map(|l| l.abs()))
            .collect();
        let given: Vec<i32> = given
            .into_iter()
            .flatten()
            .filter(|l| named.contains(&l.abs()))
            .collect();
        let torn = (0..parts as u32).filter(|&part| state[part as usize] == TORN);
        let (mut torn, mut open) = (torn.collect::<BTreeSet<u32>>(), BTreeSet::new());
        let of = |items: &[usize]| -> BTreeSet<u32> {
            items.iter().filter_map(|&g| part_of[g]).collect()
        };
        while !active.is_empty() {
            if self.exhausted() {
                open.extend(of(&active));
                break;
            }
            match self.search_under(&given, &active, None) {
                Found::Model(s) if self.accepted(&s, &active, None) => break,
                Found::Refuted(core) => {
                    let named = of(&core);
                    // Parts share nothing but what is certain, so a refutation rests on
                    // one of them. One that names several is not laid on any.
                    match named.len() {
                        1 => torn.extend(named.iter().copied()),
                        _ => open.extend(named.iter().copied()),
                    }
                    active.retain(|&g| part_of[g].is_some_and(|part| !named.contains(&part)));
                }
                _ => {
                    open.extend(of(&active));
                    break;
                }
            }
        }
        Some((torn, open))
    }

    /// The scenario these literals leave, every claim they do not speak of being held as
    /// `rest`, and every choice that is not made taking its first value they allow.
    fn finished(&self, forced: &[i32], rest: bool) -> Scenario {
        let mut value = vec![0i8; self.vars + 1];
        for &l in forced {
            value[l.unsigned_abs() as usize] = if l > 0 { 1 } else { -1 };
        }
        let is = |var: i32| value[var as usize];
        Scenario {
            claims: self
                .claim
                .iter()
                .map(|&var| if is(var) == 0 { rest } else { is(var) == 1 })
                .collect(),
            picks: self
                .pick
                .iter()
                .map(|values| {
                    let made = values.iter().position(|&var| is(var) == 1);
                    let open = || values.iter().position(|&var| is(var) == 0);
                    let taken = made.or_else(open);
                    (0..values.len()).map(|at| Some(at) == taken).collect()
                })
                .collect(),
        }
    }

    /// What is left for the checks made apart from the solver, for the tests.
    #[cfg(test)]
    pub(super) fn checks_left(&self) -> u64 {
        self.checks
    }

    /// Solver steps spent so far, for the tests.
    #[cfg(test)]
    pub(super) fn worked(&self) -> u64 {
        self.limits.search.steps - self.left.steps
    }

    /// [`Engine::shrink`] on any set of items that cannot hold together, or cannot hold with
    /// `against`, for the tests.
    #[cfg(test)]
    pub(super) fn reduce(&mut self, set: Vec<usize>, against: Option<Lit>) -> (Vec<usize>, bool) {
        self.shrink(set, against)
    }

    fn settle(&mut self, core: Vec<usize>) -> Conflict {
        let (set, smallest) = self.shrink(core, None);
        let proof = self.certify(&set, None);
        Conflict {
            items: set.into_iter().map(ItemId).collect(),
            smallest: smallest && proof.is_some(),
            proof,
        }
    }

    // Rank guarded repairs by (host trust lost, call trust lost). The sum
    // of all stated trusts is bounded by HOST.items * MAX_TRUST < 2^31.
    // The rank therefore fits in u64, including a call with many statements.
    fn repair_weights(&self) -> Vec<u64> {
        let trust = |item: &Item| u64::from(item.trust.unwrap_or(0));
        let unit = if self.t.demoted() {
            1 + self
                .t
                .items
                .iter()
                .filter(|item| item.origin == Origin::Call)
                .map(trust)
                .sum::<u64>()
        } else {
            1
        };
        self.t
            .items
            .iter()
            .map(|item| {
                let priority = if item.origin == Origin::Host { unit } else { 1 };
                trust(item) * priority
            })
            .collect()
    }

    /// A refuted set, a little smaller when the solver finds it so on the set alone.
    fn tighten(&mut self, mut core: Vec<usize>) -> Vec<usize> {
        for _ in 0..2 {
            if !self.roomy() {
                break;
            }
            match self.search(&core, None) {
                Found::Refuted(smaller) if smaller.len() < core.len() => core = smaller,
                _ => break,
            }
        }
        core
    }

    /// The assumptions and abandonable rules that what is firm contradicts by unit
    /// propagation alone: one pass finds them all, where the search would find one a round.
    /// A claim a thousand others rest on, once refuted, takes the thousand with it; found
    /// one by one, that was a round each, each over every conflict found before.
    pub(super) fn ruled_out(&mut self) -> Vec<usize> {
        #[cfg(test)]
        PASSES.with(|passes| passes.set(passes.get() + 1));
        let clauses: Vec<&Vec<i32>> = self
            .firm
            .iter()
            .flat_map(|&g| self.groups[g].iter())
            .collect();
        // Not at the price of the counting that proves a repair the cheapest.
        let size: u64 = clauses.iter().map(|c| c.len() as u64 + 1).sum();
        if size.saturating_mul(3).saturating_add(self.vars as u64) > self.checks / 4 {
            return vec![];
        }
        let Some(Some(forced)) = proof::propagated(self.vars, &clauses, &mut self.checks) else {
            return vec![];
        };
        let mut value = vec![0i8; self.vars + 1];
        for l in forced {
            value[l.unsigned_abs() as usize] = if l > 0 { 1 } else { -1 };
        }
        let fails = |l: &i32| value[l.unsigned_abs() as usize] == if *l > 0 { -1 } else { 1 };
        let gone = |g: &usize| {
            self.groups[*g]
                .iter()
                .any(|clause| clause.iter().all(fails))
        };
        self.soft.iter().copied().filter(gone).collect()
    }

    /// What to give up, cheapest first. Every conflict found names assumptions of which one
    /// at least must go; the cheapest set that takes one from each is tried, and either the
    /// rest holds together — a repair, and no cheaper one exists — or it shows a conflict
    /// not yet known.
    fn repair(
        &mut self,
        first: &Conflict,
        wanted: usize,
        out: &mut Answer,
    ) -> Option<(Vec<usize>, Scenario)> {
        // What is left once the first repair is made, and a scenario of it.
        let mut repaired = None;
        let soft_of = |core: &[usize], t: &Theory| -> Vec<usize> {
            core.iter()
                .copied()
                .filter(|&g| t.items[g].trust.is_some())
                .collect()
        };
        let first_items: Vec<usize> = first.items.iter().map(|i| i.0).collect();
        let mut cores = vec![soft_of(&first_items, self.t)];
        let mut certified = first.proof.is_some();
        let mut found: Vec<Vec<usize>> = vec![];
        let weights = self.repair_weights();
        if cores[0].is_empty() {
            out.repairs_open = true;
            return None;
        }
        // Whether what is firm was read for all it rules out, or need not be: among a few
        // assumptions, a search each costs less than reading every firm clause. And how
        // many assumptions were found alone against what is firm.
        let mut passed = self.soft.len() < MANY;
        let mut lone = usize::from(cores[0].len() == 1);
        for _ in 0..REPAIR_ROUNDS {
            if found.len() >= wanted {
                break;
            }
            let give_up = match proof::cheapest_hitting(&cores, &weights, &found, &mut self.checks)
            {
                None => {
                    out.repairs_open = true;
                    break;
                }
                Some(None) => {
                    let items = self.groups.len();
                    let checked = certified
                        && proof::none_other(&cores, &found, items, &mut self.checks) == Some(true);
                    out.no_other_repair = Some(checked);
                    break;
                }
                Some(Some(set)) => set,
            };
            let rest: Vec<usize> = (0..self.groups.len())
                .filter(|g| !give_up.contains(g))
                .collect();
            match self.search(&rest, None) {
                Found::Model(s) if self.accepted(&s, &rest, None) => {
                    let rank: u64 = give_up.iter().map(|&g| weights[g]).sum();
                    if found.is_empty() {
                        out.cheapest_proved = certified
                            && proof::none_cheaper(&cores, &weights, rank, &mut self.checks)
                                == Some(true);
                    }
                    // Preserve the public cost as the sum of the original trusts.
                    let cost = give_up
                        .iter()
                        .map(|&g| u64::from(self.t.items[g].trust.unwrap_or(0)))
                        .sum();
                    out.repairs.push(Repair {
                        give_up: give_up.iter().copied().map(ItemId).collect(),
                        cost,
                    });
                    if found.is_empty() {
                        repaired = Some((rest, s));
                    }
                    found.push(give_up);
                }
                Found::Refuted(core) => {
                    // The conflict found, then every other one apart from it: without the
                    // assumptions of each, what is left is searched again. Conflicts that
                    // share nothing are thus all found in one round, a search each, where
                    // a round each meant counting every set again a round later.
                    let (mut core, mut rest) = (core, rest);
                    let mut known_refuted = false;
                    loop {
                        core = self.tighten(core);
                        let soft = soft_of(&core, self.t);
                        // What is known was checked to hold together: a conflict has an
                        // assumption.
                        if soft.is_empty() {
                            known_refuted = true;
                            break;
                        }
                        certified &= self.certify(&core, None).is_some();
                        let mut gone: BTreeSet<usize> = BTreeSet::new();
                        // Assumptions alone against what is firm, one after the other:
                        // others may well be, and one pass finds them all, which are then
                        // not searched for one by one. Not for one or two, which is what a
                        // call contradicted by its host shows: the pass reads every firm
                        // clause of the host.
                        lone += usize::from(soft.len() == 1);
                        if lone >= LONE && !passed {
                            passed = true;
                            gone.extend(self.ruled_out());
                            cores.extend(gone.iter().map(|&g| vec![g]));
                        }
                        // Not after a conflict or two, which is all most theories have:
                        // the search that finds no other is then a search for nothing.
                        let on = cores.len() + 1 >= SEVERAL && !self.exhausted();
                        if on {
                            gone.extend(soft.iter().copied());
                            rest.retain(|g| !gone.contains(g));
                        }
                        cores.push(soft);
                        if !on {
                            break;
                        }
                        match self.search(&rest, None) {
                            Found::Refuted(next) => core = next,
                            _ => break,
                        }
                    }
                    if known_refuted {
                        out.repairs_open = true;
                        break;
                    }
                }
                _ => {
                    out.repairs_open = true;
                    break;
                }
            }
        }
        if found.len() < wanted && out.no_other_repair.is_none() {
            out.repairs_open = true;
        }
        repaired
    }

    /// Steer the next scenario away from every literal still in doubt: whatever is not
    /// forced then tends to fall in one search instead of one each.
    fn steer(&mut self, doubt: &[Lit]) {
        for &lit in doubt {
            let away = self.code(!lit);
            self.dead |= self.solver.prefer(away).is_err();
        }
    }

    /// The claim or the value a variable of the clauses stands for, when it stands for one.
    fn lit_of(&self, code: i32) -> Option<Lit> {
        let atom = *self.atoms.get(code.unsigned_abs() as usize - 1)?;
        Some(self.t.literal(atom, code > 0))
    }

    /// The literals that hold in every scenario of `active`, starting from one of them.
    /// Unit propagation gives most of them at once, with no search: in a graph of claims
    /// that is nearly all there is. Each of the others is tried by asking for a scenario
    /// without it; a scenario found also clears every other literal it does not have.
    fn backbone(
        &mut self,
        active: &[usize],
        model: &Scenario,
        level: Level,
        known: &BTreeSet<Lit>,
        out: &mut Answer,
    ) {
        let claims = (0..self.t.claims.len() as u32).map(Atom::Claim);
        let mut ordered: Vec<Lit> = claims
            .map(|atom| {
                let lit = self.t.literal(atom, true);
                if model.holds(lit) { lit } else { !lit }
            })
            .collect();
        // The value a choice takes first: once it is forced, the others need no search.
        let mut others = vec![];
        for (c, values) in self.t.choices.iter().enumerate() {
            for j in 0..values.values.len() {
                let atom = Atom::Pick(c as u32, j as u32);
                let lit = self.t.literal(atom, true);
                if model.holds(lit) {
                    ordered.push(lit);
                } else {
                    others.push(!lit);
                }
            }
        }
        ordered.extend(others);
        // Everything below is kept by the place of a literal among the solver's: a hundred
        // thousand claims are a hundred thousand lookups a scenario, not a tree each.
        let slots = 2 * (self.vars + 1);
        let slot = |code: i32| 2 * code.unsigned_abs() as usize + usize::from(code < 0);
        let mut known_at = vec![false; slots];
        for &lit in known {
            known_at[slot(self.code(lit))] = true;
        }
        // What is found to follow, and how it was checked.
        let mut found: Vec<Option<Option<Checker>>> = vec![None; slots];
        let mut settled = vec![false; self.t.choices.len()];
        let settle = |lit: Lit, settled: &mut Vec<bool>| {
            if let (Atom::Pick(c, _), true) = (lit.atom, lit.holds) {
                settled[c as usize] = true;
            }
        };
        for &lit in known {
            settle(lit, &mut settled);
        }
        let clauses: Vec<&Vec<i32>> = active.iter().flat_map(|&g| self.groups[g].iter()).collect();
        if let Some(Some(forced)) = proof::propagated(self.vars, &clauses, &mut self.checks) {
            for lit in forced.into_iter().filter_map(|code| self.lit_of(code)) {
                // A scenario of these clauses has every literal they force.
                let at = slot(self.code(lit));
                if !known_at[at] && model.holds(lit) {
                    found[at] = Some(Some(Checker::Propagation));
                    settle(lit, &mut settled);
                }
            }
        }
        let mut in_doubt = vec![false; slots];
        let mut alive: Vec<Lit> = vec![];
        for &lit in &ordered {
            let at = slot(self.code(lit));
            if !known_at[at] && found[at].is_none() {
                in_doubt[at] = true;
                alive.push(lit);
            }
        }
        // A value that is not taken needs no search once another value is forced.
        let idle = |lit: &Lit, settled: &[bool]| match (lit.atom, lit.holds) {
            (Atom::Pick(c, _), false) => settled[c as usize],
            _ => false,
        };
        let mut cleared: Vec<Lit> = vec![];
        for &lit in &ordered {
            let at = slot(self.code(lit));
            if !in_doubt[at] || idle(&lit, &settled) {
                continue;
            }
            in_doubt[at] = false;
            alive.retain(|l| in_doubt[slot(self.code(*l))]);
            if self.exhausted() {
                out.unexamined += 1 + alive.iter().filter(|l| !idle(l, &settled)).count();
                break;
            }
            self.steer(&alive);
            match self.search(active, Some(!lit)) {
                Found::Model(s) => {
                    // What a scenario has just cleared goes back to where the first one
                    // had it. Left where the last search pushed it, it holds its
                    // neighbours in place: of two claims that exclude each other, the
                    // first moved kept the second from moving, one search a pair.
                    cleared.clear();
                    alive.retain(|l| {
                        let stays = s.holds(*l);
                        if !stays {
                            in_doubt[slot(self.code(*l))] = false;
                            cleared.push(*l);
                        }
                        stays
                    });
                    // With nothing left in doubt, nothing is held in place.
                    if !alive.is_empty() {
                        cleared.push(lit);
                        for &back in &cleared {
                            let home = self.code(back);
                            self.dead |= self.solver.prefer(home).is_err();
                        }
                    }
                }
                Found::Refuted(core) => {
                    let proof = self.certify(&core, Some(!lit));
                    settle(lit, &mut settled);
                    found[at] = Some(proof);
                }
                Found::Unknown => out.unexamined += 1,
            }
        }
        for lit in ordered {
            if let Some(proof) = found[slot(self.code(lit))].filter(|_| !idle(&lit, &settled)) {
                out.consequences.push(Consequence { lit, level, proof });
            }
        }
    }

    /// What `target` rests on at one level: a set none of which can be dropped, the proof,
    /// and for each member whether `target` still follows without it.
    fn grounds(
        &mut self,
        target: Lit,
        core: Vec<usize>,
        active: &[usize],
    ) -> (Vec<Ground>, bool, Option<Checker>) {
        let against = Some(!target);
        let (set, smallest) = self.shrink(core, against);
        let proof = self.certify(&set, against);
        let mut from = vec![];
        let (mut rotation, mut shown) = (None, vec![]);
        for &g in &set {
            // A neighbour of a scenario already found shows that nothing else gives the
            // target once this one is gone.
            let needed = if shown.get(g) == Some(&true) {
                Some(true)
            } else {
                let without: Vec<usize> = active.iter().copied().filter(|&h| h != g).collect();
                match self.search(&without, against) {
                    Found::Model(s) if self.accepted(&s, &without, against) => {
                        if set.len() >= LONG {
                            self.turn(&mut rotation, active, &s, g, against, &mut shown);
                        }
                        Some(true)
                    }
                    Found::Refuted(other) => self.certify(&other, against).map(|_| false),
                    _ => None,
                }
            };
            from.push(Ground {
                item: ItemId(g),
                needed,
            });
        }
        (from, smallest && proof.is_some(), proof)
    }

    /// A refutation that rests on nothing supposed, when there is one. Which of two the
    /// search finds first is its own affair; the answer says "certain" of the one and "given
    /// what is supposed" of the other, and what follows without the supposition is certain.
    fn unsupposed(&mut self, core: Vec<usize>, active: &[usize], target: Lit) -> Vec<usize> {
        let supposed = |g: &usize| {
            matches!(
                self.t.items[*g].what,
                What::Statement {
                    said: Said::Supposed,
                    ..
                }
            )
        };
        if !core.iter().any(supposed) || !self.roomy() {
            return core;
        }
        let without: Vec<usize> = active.iter().copied().filter(|g| !supposed(g)).collect();
        match self.search(&without, Some(!target)) {
            Found::Refuted(other) => other,
            _ => core,
        }
    }

    /// Does `lit` follow, is it ruled out, or neither? Asked of what is known first, then
    /// of everything when everything holds together.
    fn explain(&mut self, lit: Lit, levels: &[(Level, Vec<usize>)], mentioned: bool) -> Reason {
        let mut reason = Reason {
            lit,
            verdict: Verdict::Unsettled,
            level: None,
            from: vec![],
            smallest: false,
            proof: None,
            unmentioned: !mentioned,
        };
        let mut open = false;
        for (level, active) in levels {
            // A scenario without it, then one with it: with both, it is open at this level.
            let mut both = true;
            for (target, verdict) in [(lit, Verdict::Follows), (!lit, Verdict::RuledOut)] {
                match self.search(active, Some(!target)) {
                    Found::Refuted(core) => {
                        let core = self.unsupposed(core, active, target);
                        let (from, smallest, proof) = self.grounds(target, core, active);
                        reason.verdict = match proof {
                            Some(_) => verdict,
                            None => Verdict::Unsettled,
                        };
                        reason.level = Some(*level);
                        reason.from = from;
                        reason.smallest = smallest;
                        reason.proof = proof;
                        return reason;
                    }
                    Found::Model(s) if self.accepted(&s, active, Some(!target)) => {}
                    _ => both = false,
                }
            }
            open = both;
        }
        if open {
            reason.verdict = Verdict::Open;
        }
        reason
    }

    #[cfg(feature = "composition")]
    pub(super) fn metered(mut self, query: &Query) -> (Answer, u64, u64, u64) {
        self.strict = true;
        let answer = self.answer(query);
        (
            answer,
            self.limits.search.steps - self.left.steps,
            self.limits.checks - self.checks,
            self.limits.search.decisions - self.left.decisions,
        )
    }

    pub(super) fn answer(&mut self, query: &Query) -> Answer {
        let mut out = Answer::blank(self.t);
        let firm = self.firm.clone();
        let all: Vec<usize> = (0..self.groups.len()).collect();
        let known = match self.search(&firm, None) {
            Found::Refuted(core) => {
                out.status = Status::Contradiction;
                out.conflict = Some(self.settle(core));
                out.conflicts = self.spent;
                return out;
            }
            Found::Model(s) if self.accepted(&s, &firm, None) => s,
            _ => {
                out.conflicts = self.spent;
                return out;
            }
        };
        out.known_holds = true;
        // The scenario of everything, when everything holds together; otherwise what is left
        // once the first repair is made, with a scenario of it.
        let mut whole = None;
        let mut repaired = None;
        if self.soft.is_empty() {
            out.status = Status::Consistent;
        } else {
            match self.search(&all, None) {
                Found::Model(s) if self.accepted(&s, &all, None) => {
                    out.status = Status::Consistent;
                    whole = Some(s);
                }
                Found::Refuted(core) => {
                    out.status = Status::Conflict;
                    let conflict = self.settle(core);
                    let wanted = query.repairs.clamp(1, MAX_REPAIRS);
                    repaired = self.repair(&conflict, wanted, &mut out);
                    out.conflict = Some(conflict);
                }
                _ => {}
            }
        }
        if query.consequences {
            out.derived = true;
            self.backbone(&firm, &known, Level::Certain, &BTreeSet::new(), &mut out);
            let certain: BTreeSet<Lit> = out.consequences.iter().map(|c| c.lit).collect();
            if let Some(model) = &whole {
                self.backbone(&all, model, Level::Expected, &certain, &mut out);
            } else if let Some((rest, model)) = &repaired {
                self.backbone(rest, model, Level::Repaired, &certain, &mut out);
            }
        }
        if !query.why.is_empty() {
            let mut levels = vec![(Level::Certain, firm)];
            if let Some((rest, _)) = repaired {
                levels.push((Level::Repaired, rest));
            }
            if whole.is_some() {
                levels.push((Level::Expected, all));
            }
            let mut mentioned: BTreeSet<Atom> = BTreeSet::new();
            for item in self.t.items.iter() {
                match &item.what {
                    What::Statement { lit, .. } => {
                        mentioned.insert(lit.atom);
                    }
                    What::Rule { body, .. } => {
                        let (a, b): (&[Lit], &[Lit]) = match body {
                            Body::If { when, then, .. } => (when, then),
                            Body::Never(of) | Body::Any(of) | Body::Count { of, .. } => (of, &[]),
                        };
                        mentioned.extend(a.iter().chain(b).map(|l| l.atom));
                    }
                    What::Domain(_) => {}
                }
            }
            // A literal of another theory names nothing here: it is left out.
            let asked: Vec<Lit> = query
                .why
                .iter()
                .copied()
                .filter(|l| self.t.has(*l))
                .collect();
            for lit in asked {
                let seen = matches!(lit.atom, Atom::Pick(..)) || mentioned.contains(&lit.atom);
                let reason = self.explain(lit, &levels, seen);
                out.why.push(reason);
            }
        }
        out.conflicts = self.spent;
        out
    }
}
