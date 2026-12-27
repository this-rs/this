//! Open-size incremental CDCL, next to the bounded MRV2 kernel — which it leaves untouched.
//!
//! Same contract as `cdcl_mrv2`: deterministic work counters instead of a clock, and raw
//! witnesses that are not verdicts. Replay a model with [`model_satisfies`] and a
//! refutation with [`rup_refutes`] (or any RUP checker) before rendering a verdict.
//!
//! What differs from the kernel:
//! - no cap on variables, clauses or clause length: the caller's [`Budget`] is the only
//!   bound on work, so this is for host code that owns its inputs, not for a tool boundary;
//! - clauses can be added between two solves, and a solve can run under assumptions; a
//!   refutation then names the assumptions that cannot hold together;
//! - the search is built for size: activity heap, saved phases, Luby restarts, learned
//!   clause minimisation and a learned-clause database that is reduced as it grows;
//! - cardinality constraints (`at most k of these literals`) are encoded on request;
//! - on a small hard formula the decisions can be picked by looking at the formula as it
//!   stands instead of at past conflicts ([`Branching`]).
pub use crate::cdcl_mrv2::Error;
pub mod drat;

const NONE: u32 = u32::MAX;
const RESTART_UNIT: u64 = 100;
const RESCALE: f64 = 1e100;

/// What one solve may spend. A limit is checked between two units of work (one literal's
/// watch scan, one conflict analysis, one decision, one database reduction): `conflicts`
/// and `decisions` never pass their limit, `propagations` and `steps` can pass it by one unit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Budget {
    pub conflicts: u64,
    pub decisions: u64,
    pub propagations: u64,
    pub steps: u64,
}

/// Counters of one solve.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Metrics {
    pub conflicts: u64,
    pub decisions: u64,
    pub propagations: u64,
    pub steps: u64,
    pub restarts: u64,
    pub reductions: u64,
    /// Decisions tried by [`Branching::Lookahead`], the undone ones and the kept ones.
    pub tries: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Witness {
    /// One value per variable, variable `v` at index `v - 1`.
    Model(Vec<bool>),
    /// No model under the assumptions of this solve. `core` is a subset of them that cannot
    /// hold together; it is empty when the clauses alone are contradictory. `lemmas`, when
    /// the proof log is on, are addition-only RUP steps since the solver was created; the
    /// last one negates `core` (the empty clause for an empty core). Not general DRAT.
    Refuted {
        core: Vec<i32>,
        lemmas: Option<Vec<Vec<i32>>>,
    },
    /// A limit was reached. No partial witness; the solver stays usable.
    Unknown,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Attempt {
    pub witness: Witness,
    pub metrics: Metrics,
}

/// How the search picks the variable of a decision. Whatever the rule, the value tried
/// first is the saved one ([`Solver::prefer`], then the last value the search gave).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Branching {
    /// The variable most involved in recent conflicts. A decision costs the same on a
    /// formula of any size: the rule for large inputs.
    #[default]
    Activity,
    /// The variable that weighs most on the given clauses still open, a clause down to two
    /// literals counting five times: the highest `pos * neg + pos + neg` over its two signs,
    /// lowest variable on ties. A decision reads every given clause once.
    Residual,
    /// The `width` best variables of [`Branching::Residual`] are each tried both ways by
    /// unit propagation. A try is worth what it does to the formula: every variable it forces
    /// counts for its `Residual` weight, and every given clause it shortens to two literals
    /// for the product of the weights of the opposites of those two literals (how readily
    /// the rest of the formula will force one of them). The variable whose two tries are
    /// worth the most is decided (`a * b * 1024 + a + b`, first of the shortlist on ties). A
    /// try that ends in a conflict is kept as the decision: its conflict is counted and
    /// learned from like any other, so no conflict hides in the tries. For small hard
    /// formulas: a decision costs up to `2 * width` propagations. `width` 0 is `Residual`.
    Lookahead { width: u32 },
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Options {
    /// Deterministic diversification of the initial order and phases. Same seed, same search.
    pub seed: u64,
    /// Literals the proof log may hold; 0 turns the log off. With the log on, a search that
    /// would exceed it ends with `Unknown`, as in the kernel.
    pub proof_literals: u64,
    pub branching: Branching,
}

struct Clause {
    lits: Vec<i32>,
    learnt: bool,
    lbd: u32,
}

#[derive(Clone, Copy)]
struct Watch {
    clause: u32,
    blocker: i32,
}

struct Log {
    lemmas: Vec<Vec<i32>>,
    literals: u64,
    cap: u64,
}

enum Flow {
    Quiet,
    Conflict(u32),
    Spent,
}

enum Choice {
    Literal(i32),
    /// A try ran into this clause; the trail holds the try as a decision.
    Conflict(u32),
    Spent,
}

pub struct Solver {
    clauses: Vec<Clause>,
    learnts: usize,
    max_learnts: usize,
    watches: Vec<Vec<Watch>>,
    val: Vec<i8>,
    level: Vec<u32>,
    reason: Vec<u32>,
    trail: Vec<i32>,
    lim: Vec<usize>,
    qhead: usize,
    activity: Vec<f64>,
    inc: f64,
    heap: Vec<u32>,
    pos: Vec<u32>,
    phase: Vec<bool>,
    seen: Vec<bool>,
    stale: bool,
    ok: bool,
    seed: u64,
    branching: Branching,
    /// Per literal, the given clauses that hold it. Built when a lookahead needs it.
    occurrences: Vec<Vec<u32>>,
    indexed: bool,
    log: Option<Log>,
    m: Metrics,
    budget: Budget,
}

fn var(l: i32) -> usize {
    l.unsigned_abs() as usize
}
fn idx(l: i32) -> usize {
    2 * var(l) + usize::from(l < 0)
}
fn mix(mut x: u64) -> u64 {
    x = x.wrapping_add(0x9E37_79B9_7F4A_7C15);
    x = (x ^ (x >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    x ^ (x >> 31)
}
/// The `Residual` weight of a variable, from the weights of its two signs.
fn heft(pos: &[u64], neg: &[u64], v: usize) -> u64 {
    pos[v]
        .saturating_mul(neg[v])
        .saturating_add(pos[v])
        .saturating_add(neg[v])
}
fn luby(mut i: u64) -> u64 {
    // 1 1 2 1 1 2 4 1 1 2 1 1 2 4 8 ...
    let (mut size, mut seq) = (1u64, 0u32);
    while size < i + 1 {
        seq += 1;
        size = 2 * size + 1;
    }
    while size - 1 != i {
        size = (size - 1) / 2;
        seq -= 1;
        i %= size;
    }
    1 << seq
}

impl Default for Solver {
    fn default() -> Self {
        Self::new(Options::default())
    }
}

impl Solver {
    pub fn new(options: Options) -> Self {
        Self {
            clauses: vec![],
            learnts: 0,
            max_learnts: 4_000,
            watches: vec![vec![], vec![]],
            val: vec![0],
            level: vec![0],
            reason: vec![NONE],
            trail: vec![],
            lim: vec![],
            qhead: 0,
            activity: vec![0.],
            inc: 1.,
            heap: vec![],
            pos: vec![NONE],
            phase: vec![false],
            seen: vec![false],
            stale: false,
            ok: true,
            seed: options.seed,
            branching: options.branching,
            occurrences: vec![],
            indexed: false,
            log: (options.proof_literals > 0).then(|| Log {
                lemmas: vec![],
                literals: 0,
                cap: options.proof_literals,
            }),
            m: Metrics::default(),
            budget: Budget {
                conflicts: 0,
                decisions: 0,
                propagations: 0,
                steps: 0,
            },
        }
    }

    /// Number of variables. They are named `1..=vars()`.
    pub fn vars(&self) -> usize {
        self.val.len() - 1
    }

    /// A fresh variable, as its positive literal.
    pub fn new_var(&mut self) -> Result<i32, Error> {
        let v = self.val.len();
        if v >= i32::MAX as usize {
            return Err(Error::InvalidInput);
        }
        let draw = if self.seed == 0 {
            0
        } else {
            mix(self.seed ^ (v as u64).wrapping_mul(0xD6E8_FEB8_6659_FD93))
        };
        self.val.push(0);
        self.level.push(0);
        self.reason.push(NONE);
        // A seed only breaks the initial ties: below one clause occurrence (0.01).
        self.activity
            .push((draw >> 11) as f64 * (1e-3 / (1u64 << 53) as f64));
        self.phase.push(draw & 1 == 1);
        self.seen.push(false);
        self.pos.push(NONE);
        self.watches.push(vec![]);
        self.watches.push(vec![]);
        self.indexed = false;
        self.heap_insert(v as u32);
        Ok(v as i32)
    }

    /// Make sure variables `1..=n` exist.
    pub fn reserve(&mut self, n: usize) -> Result<(), Error> {
        while self.vars() < n {
            self.new_var()?;
        }
        Ok(())
    }

    /// The value a variable takes when the search has to choose one.
    pub fn prefer(&mut self, literal: i32) -> Result<(), Error> {
        self.admit(literal)?;
        self.phase[var(literal)] = literal > 0;
        Ok(())
    }

    fn admit(&self, l: i32) -> Result<(), Error> {
        if l == 0 || l == i32::MIN || var(l) > self.vars() {
            Err(Error::InvalidInput)
        } else {
            Ok(())
        }
    }

    fn value(&self, l: i32) -> i8 {
        let v = self.val[var(l)];
        if l > 0 { v } else { -v }
    }

    /// Add a clause over existing variables. Duplicates are dropped, a tautology is ignored.
    pub fn add_clause(&mut self, clause: &[i32]) -> Result<(), Error> {
        for &l in clause {
            self.admit(l)?;
        }
        if !self.ok {
            return Ok(());
        }
        let mut c = clause.to_vec();
        c.sort_unstable();
        c.dedup();
        if c.iter().any(|l| c.binary_search(&-l).is_ok()) {
            return Ok(());
        }
        // Occurrences seed the order; the heap is rebuilt once, at the next solve.
        for &l in &c {
            self.activity[var(l)] += 0.01;
        }
        self.stale = true;
        // Between two solves every assignment is a fact (level 0).
        if c.iter().any(|&l| self.value(l) > 0) {
            return Ok(());
        }
        c.retain(|&l| self.value(l) == 0);
        match c.len() {
            0 => self.ok = false,
            1 => self.enqueue(c[0], NONE),
            _ => {
                self.indexed = false;
                self.attach(Clause {
                    lits: c,
                    learnt: false,
                    lbd: 0,
                });
            }
        }
        Ok(())
    }

    fn attach(&mut self, c: Clause) -> u32 {
        let i = self.clauses.len() as u32;
        self.watches[idx(-c.lits[0])].push(Watch {
            clause: i,
            blocker: c.lits[1],
        });
        self.watches[idx(-c.lits[1])].push(Watch {
            clause: i,
            blocker: c.lits[0],
        });
        self.learnts += usize::from(c.learnt);
        self.clauses.push(c);
        i
    }

    fn enqueue(&mut self, l: i32, reason: u32) {
        let v = var(l);
        self.val[v] = if l > 0 { 1 } else { -1 };
        self.level[v] = self.lim.len() as u32;
        self.reason[v] = reason;
        self.trail.push(l);
    }

    fn spent(&self) -> bool {
        self.m.steps >= self.budget.steps || self.m.propagations >= self.budget.propagations
    }

    fn propagate(&mut self) -> Flow {
        while self.qhead < self.trail.len() {
            if self.spent() {
                return Flow::Spent;
            }
            let p = self.trail[self.qhead];
            self.qhead += 1;
            let mut ws = std::mem::take(&mut self.watches[idx(p)]);
            let (mut i, mut j) = (0, 0);
            let mut conflict = NONE;
            self.m.steps += 1;
            while i < ws.len() {
                let w = ws[i];
                i += 1;
                self.m.steps += 1;
                if self.value(w.blocker) > 0 {
                    ws[j] = w;
                    j += 1;
                    continue;
                }
                let ci = w.clause as usize;
                if self.clauses[ci].lits[0] == -p {
                    self.clauses[ci].lits.swap(0, 1);
                }
                let first = self.clauses[ci].lits[0];
                let kept = Watch {
                    clause: w.clause,
                    blocker: first,
                };
                if first != w.blocker && self.value(first) > 0 {
                    ws[j] = kept;
                    j += 1;
                    continue;
                }
                let len = self.clauses[ci].lits.len();
                let other = (2..len).find(|&k| self.value(self.clauses[ci].lits[k]) >= 0);
                self.m.steps += other.unwrap_or(len) as u64;
                if let Some(k) = other {
                    self.clauses[ci].lits.swap(1, k);
                    let moved = self.clauses[ci].lits[1];
                    self.watches[idx(-moved)].push(kept);
                    continue;
                }
                ws[j] = kept;
                j += 1;
                if self.value(first) < 0 {
                    conflict = w.clause;
                    self.qhead = self.trail.len();
                    while i < ws.len() {
                        ws[j] = ws[i];
                        i += 1;
                        j += 1;
                    }
                } else {
                    self.m.propagations += 1;
                    self.enqueue(first, w.clause);
                }
            }
            ws.truncate(j);
            self.watches[idx(p)] = ws;
            if conflict != NONE {
                return Flow::Conflict(conflict);
            }
        }
        Flow::Quiet
    }

    fn cancel(&mut self, level: usize) {
        if self.lim.len() <= level {
            return;
        }
        let at = self.lim[level];
        for k in (at..self.trail.len()).rev() {
            let l = self.trail[k];
            let v = var(l);
            self.val[v] = 0;
            self.reason[v] = NONE;
            self.phase[v] = l > 0;
            if self.pos[v] == NONE {
                self.heap_insert(v as u32);
            }
        }
        self.trail.truncate(at);
        self.lim.truncate(level);
        self.qhead = at;
    }

    // ---- activity heap: most active first, lowest variable on ties ----

    fn before(&self, a: u32, b: u32) -> bool {
        let (x, y) = (self.activity[a as usize], self.activity[b as usize]);
        x > y || (x == y && a < b)
    }
    fn heap_insert(&mut self, v: u32) {
        self.pos[v as usize] = self.heap.len() as u32;
        self.heap.push(v);
        self.sift_up(self.heap.len() - 1);
    }
    fn sift_up(&mut self, mut i: usize) {
        let v = self.heap[i];
        while i > 0 {
            let parent = (i - 1) / 2;
            if !self.before(v, self.heap[parent]) {
                break;
            }
            self.heap[i] = self.heap[parent];
            self.pos[self.heap[i] as usize] = i as u32;
            i = parent;
        }
        self.heap[i] = v;
        self.pos[v as usize] = i as u32;
    }
    fn sift_down(&mut self, mut i: usize) {
        let v = self.heap[i];
        loop {
            let left = 2 * i + 1;
            if left >= self.heap.len() {
                break;
            }
            let right = left + 1;
            let child = if right < self.heap.len() && self.before(self.heap[right], self.heap[left])
            {
                right
            } else {
                left
            };
            if !self.before(self.heap[child], v) {
                break;
            }
            self.heap[i] = self.heap[child];
            self.pos[self.heap[i] as usize] = i as u32;
            i = child;
        }
        self.heap[i] = v;
        self.pos[v as usize] = i as u32;
    }
    /// Put the heap back in order after activities were changed in bulk.
    fn heapify(&mut self) {
        for i in (0..self.heap.len() / 2).rev() {
            self.sift_down(i);
        }
        self.stale = false;
    }
    fn heap_pop(&mut self) -> Option<u32> {
        let top = *self.heap.first()?;
        let last = self.heap.pop()?;
        self.pos[top as usize] = NONE;
        if !self.heap.is_empty() {
            self.heap[0] = last;
            self.pos[last as usize] = 0;
            self.sift_down(0);
        }
        Some(top)
    }
    fn bump_by(&mut self, v: usize, amount: f64) {
        self.activity[v] += amount;
        if self.activity[v] > RESCALE {
            // One factor for every variable: the heap order is unchanged.
            for a in &mut self.activity {
                *a /= RESCALE;
            }
            self.inc /= RESCALE;
        }
        if self.pos[v] != NONE {
            self.sift_up(self.pos[v] as usize);
        }
    }

    // ---- decisions read from the formula as it stands ----

    /// What each sign of each variable weighs on the given clauses still open.
    fn weights(&mut self) -> (Vec<u64>, Vec<u64>) {
        let n = self.val.len();
        let (mut pos, mut neg) = (vec![0u64; n], vec![0u64; n]);
        for c in &self.clauses {
            if c.learnt {
                continue;
            }
            self.m.steps += c.lits.len() as u64 + 1;
            if c.lits.iter().any(|&l| self.value(l) > 0) {
                continue;
            }
            let open = c.lits.iter().filter(|&&l| self.value(l) == 0).count();
            let weight = if open == 2 { 5 } else { 1 };
            for &l in &c.lits {
                if self.value(l) == 0 {
                    if l > 0 {
                        pos[var(l)] += weight;
                    } else {
                        neg[var(l)] += weight;
                    }
                }
            }
        }
        (pos, neg)
    }

    fn index(&mut self) {
        self.occurrences.clear();
        self.occurrences.resize(2 * self.val.len(), vec![]);
        for (i, c) in self.clauses.iter().enumerate() {
            if !c.learnt {
                self.m.steps += c.lits.len() as u64;
                for &l in &c.lits {
                    self.occurrences[idx(l)].push(i as u32);
                }
            }
        }
        self.indexed = true;
    }

    /// What the try on top of the trail is worth: the variables it has forced, and the given
    /// clauses it has shortened to two literals, weighed by the opposites of the two they keep.
    fn worth(&mut self, pos: &[u64], neg: &[u64]) -> u64 {
        let opposite = |l: i32| if l > 0 { neg[var(l)] } else { pos[var(l)] };
        let here = self.lim.len() as u32;
        let start = self.lim[self.lim.len() - 1];
        let mut found = 0u64;
        for k in start..self.trail.len() {
            if k > start {
                found = found.saturating_add(heft(pos, neg, var(self.trail[k])));
            }
            let gone = -self.trail[k];
            for j in 0..self.occurrences[idx(gone)].len() {
                let c = &self.clauses[self.occurrences[idx(gone)][j] as usize];
                self.m.steps += c.lits.len() as u64 + 1;
                let (mut open, mut first, mut satisfied) = (0, 0, false);
                let mut kept = [0i32; 2];
                for &l in &c.lits {
                    match self.value(l) {
                        0 => {
                            if open < 2 {
                                kept[open] = l;
                            }
                            open += 1;
                        }
                        1 => {
                            satisfied = true;
                            break;
                        }
                        _ if first == 0 && self.level[var(l)] == here => first = l,
                        _ => {}
                    }
                }
                // Counted once: at the first of its literals this try made false.
                if !satisfied && open == 2 && first == gone {
                    found =
                        found.saturating_add(opposite(kept[0]).saturating_mul(opposite(kept[1])));
                }
            }
        }
        found
    }

    /// Undo a try. Unlike `cancel`, the saved phases keep what the search itself left.
    fn retract(&mut self, level: usize) {
        let at = self.lim[level];
        for k in at..self.trail.len() {
            let v = var(self.trail[k]);
            self.val[v] = 0;
            self.reason[v] = NONE;
        }
        self.trail.truncate(at);
        self.lim.truncate(level);
        self.qhead = at;
    }

    /// The next decision of `Residual` (`width` 0) or `Lookahead`. A variable is open.
    fn choose(&mut self, width: usize) -> Result<Choice, Error> {
        let (pos, neg) = self.weights();
        // Heaviest first, lowest variable on ties.
        let order = |v: &usize| (std::cmp::Reverse(heft(&pos, &neg, *v)), *v);
        let mut open: Vec<usize> = (1..self.val.len()).filter(|&v| self.val[v] == 0).collect();
        self.m.steps += open.len() as u64;
        let mut best = *open
            .iter()
            .min_by_key(|v| order(v))
            .ok_or(Error::InternalInvariant)?;
        if width > 0 {
            if !self.indexed {
                self.index();
            }
            if width < open.len() {
                open.select_nth_unstable_by_key(width - 1, order);
                open.truncate(width);
            }
            open.sort_unstable_by_key(order);
            let base = self.lim.len();
            let mut most = None;
            for &v in &open {
                let mut cut = [0u64; 2];
                for (side, l) in [v as i32, -(v as i32)].into_iter().enumerate() {
                    self.m.tries += 1;
                    self.lim.push(self.trail.len());
                    self.enqueue(l, NONE);
                    match self.propagate() {
                        Flow::Spent => {
                            self.retract(base);
                            return Ok(Choice::Spent);
                        }
                        Flow::Conflict(c) => return Ok(Choice::Conflict(c)),
                        Flow::Quiet => {
                            cut[side] = self.worth(&pos, &neg);
                            self.retract(base);
                        }
                    }
                }
                let gain = cut[0]
                    .saturating_mul(cut[1])
                    .saturating_mul(1024)
                    .saturating_add(cut[0])
                    .saturating_add(cut[1]);
                if most.is_none_or(|m| gain > m) {
                    most = Some(gain);
                    best = v;
                }
            }
        }
        Ok(Choice::Literal(if self.phase[best] {
            best as i32
        } else {
            -(best as i32)
        }))
    }

    // ---- conflict analysis ----

    /// `assumed` levels hold assumptions: they do not count in a clause's block distance.
    fn analyze(
        &mut self,
        mut conflict: u32,
        assumed: u32,
    ) -> Result<(Vec<i32>, usize, u32), Error> {
        let here = self.lim.len() as u32;
        let mut learnt = vec![0];
        let mut open = 0usize;
        let mut pivot = 0i32;
        let mut at = self.trail.len();
        loop {
            let ci = conflict as usize;
            if ci >= self.clauses.len() {
                return Err(Error::InternalInvariant);
            }
            self.m.steps += self.clauses[ci].lits.len() as u64 + 1;
            for k in 0..self.clauses[ci].lits.len() {
                let q = self.clauses[ci].lits[k];
                let v = var(q);
                if q == pivot || self.seen[v] || self.level[v] == 0 {
                    continue;
                }
                self.seen[v] = true;
                self.bump_by(v, self.inc);
                if self.level[v] >= here {
                    open += 1;
                } else {
                    learnt.push(q);
                }
            }
            loop {
                at = at.checked_sub(1).ok_or(Error::InternalInvariant)?;
                if self.seen[var(self.trail[at])] {
                    break;
                }
            }
            pivot = self.trail[at];
            self.seen[var(pivot)] = false;
            open = open.checked_sub(1).ok_or(Error::InternalInvariant)?;
            if open == 0 {
                break;
            }
            conflict = self.reason[var(pivot)];
        }
        learnt[0] = -pivot;
        // Drop the literals already implied by the others (recursive minimisation).
        let mut marked: Vec<i32> = learnt[1..].to_vec();
        let levels = learnt[1..]
            .iter()
            .fold(0u32, |a, &l| a | 1 << (self.level[var(l)] & 31));
        let mut kept = vec![learnt[0]];
        for &l in &learnt[1..] {
            if self.reason[var(l)] == NONE || !self.redundant(l, levels, &mut marked) {
                kept.push(l);
            }
        }
        for l in marked {
            self.seen[var(l)] = false;
        }
        // The second watch is a literal of the level the search returns to.
        let mut back = 0usize;
        if kept.len() > 1 {
            let k = (1..kept.len())
                .max_by_key(|&k| (self.level[var(kept[k])], std::cmp::Reverse(k)))
                .unwrap_or(1);
            kept.swap(1, k);
            back = self.level[var(kept[1])] as usize;
        }
        // Assumed literals go last: they stay false for the whole solve, so a search for
        // another literal to watch should meet the others first.
        if assumed > 0 && kept.len() > 2 {
            kept[2..].sort_by_key(|&l| self.level[var(l)] <= assumed);
        }
        // Literal block distance: how many decision levels the clause spans.
        let mut spans: Vec<u32> = kept
            .iter()
            .map(|&l| self.level[var(l)].max(assumed))
            .collect();
        spans.sort_unstable();
        spans.dedup();
        Ok((kept, back, spans.len() as u32))
    }

    /// True when `p` follows from literals already in the learned clause.
    fn redundant(&mut self, p: i32, levels: u32, marked: &mut Vec<i32>) -> bool {
        let top = marked.len();
        let mut stack = vec![p];
        while let Some(q) = stack.pop() {
            let ci = self.reason[var(q)] as usize;
            self.m.steps += self.clauses[ci].lits.len() as u64;
            for k in 0..self.clauses[ci].lits.len() {
                let l = self.clauses[ci].lits[k];
                let v = var(l);
                if v == var(q) || self.seen[v] || self.level[v] == 0 {
                    continue;
                }
                if self.reason[v] != NONE && levels & (1 << (self.level[v] & 31)) != 0 {
                    self.seen[v] = true;
                    stack.push(l);
                    marked.push(l);
                } else {
                    for &m in &marked[top..] {
                        self.seen[var(m)] = false;
                    }
                    marked.truncate(top);
                    return false;
                }
            }
        }
        true
    }

    /// The assumptions that force `failed` to be false, `failed` included.
    fn failed_core(&mut self, failed: i32) -> Vec<i32> {
        let mut core = vec![failed];
        if self.lim.is_empty() {
            return core;
        }
        self.seen[var(failed)] = true;
        for k in (self.lim[0]..self.trail.len()).rev() {
            let l = self.trail[k];
            let v = var(l);
            if !self.seen[v] {
                continue;
            }
            self.seen[v] = false;
            if self.reason[v] == NONE {
                core.push(l);
            } else {
                let ci = self.reason[v] as usize;
                self.m.steps += self.clauses[ci].lits.len() as u64;
                for k in 0..self.clauses[ci].lits.len() {
                    let q = self.clauses[ci].lits[k];
                    if var(q) != v && self.level[var(q)] > 0 {
                        self.seen[var(q)] = true;
                    }
                }
            }
        }
        self.seen[var(failed)] = false;
        core
    }

    // ---- learned clause database ----

    /// At level 0: forget the less useful half of the learned clauses, and simplify every
    /// clause by the facts known so far.
    fn reduce(&mut self) {
        self.m.reductions += 1;
        for k in 0..self.trail.len() {
            self.reason[var(self.trail[k])] = NONE;
        }
        let mut order: Vec<usize> = (0..self.clauses.len())
            .filter(|&i| self.clauses[i].learnt && self.clauses[i].lbd > 2)
            .collect();
        // Worst first: many decision levels, then long, then old.
        order.sort_by_key(|&i| {
            (
                std::cmp::Reverse(self.clauses[i].lbd),
                std::cmp::Reverse(self.clauses[i].lits.len()),
                i,
            )
        });
        let mut drop = vec![false; self.clauses.len()];
        for &i in order.iter().take(order.len() / 2) {
            drop[i] = true;
        }
        let old = std::mem::take(&mut self.clauses);
        self.m.steps += old.len() as u64;
        for w in &mut self.watches {
            w.clear();
        }
        self.learnts = 0;
        for (i, mut c) in old.into_iter().enumerate() {
            self.m.steps += c.lits.len() as u64;
            if drop[i] || c.lits.iter().any(|&l| self.value(l) > 0) {
                continue;
            }
            c.lits.retain(|&l| self.value(l) == 0);
            match c.lits.len() {
                0 => self.ok = false,
                1 => self.enqueue(c.lits[0], NONE),
                _ => {
                    self.attach(c);
                }
            }
        }
        self.max_learnts += self.max_learnts / 10 + 1;
        self.indexed = false;
    }

    fn record(&mut self, lemma: &[i32]) -> bool {
        match &mut self.log {
            None => true,
            Some(log) => {
                log.literals += lemma.len() as u64 + 1;
                if log.literals > log.cap {
                    return false;
                }
                log.lemmas.push(lemma.to_vec());
                true
            }
        }
    }

    fn refuted(&mut self, core: Vec<i32>) -> Witness {
        let last: Vec<i32> = core.iter().map(|l| -l).collect();
        if !self.record(&last) {
            return Witness::Unknown;
        }
        let lemmas = self.log.as_mut().map(|log| {
            let all = log.lemmas.clone();
            // The closing step belongs to this solve only, unless it settles the clauses.
            if !last.is_empty() {
                log.lemmas.pop();
                log.literals -= last.len() as u64 + 1;
            }
            all
        });
        Witness::Refuted { core, lemmas }
    }

    /// Search for a model in which every assumption holds.
    pub fn solve(&mut self, assumptions: &[i32], budget: Budget) -> Result<Attempt, Error> {
        for &l in assumptions {
            self.admit(l)?;
        }
        self.m = Metrics::default();
        self.budget = budget;
        self.max_learnts = self
            .max_learnts
            .max((self.clauses.len() - self.learnts) / 3);
        if self.stale {
            self.heapify();
        }
        let witness = self.search(assumptions)?;
        self.cancel(0);
        Ok(Attempt {
            witness,
            metrics: self.m,
        })
    }

    fn search(&mut self, assumptions: &[i32]) -> Result<Witness, Error> {
        if !self.ok {
            return Ok(self.refuted(vec![]));
        }
        let (mut round, mut since) = (0u64, 0u64);
        // The conflict of a try the lookahead kept as a decision, for the next turn.
        let mut met = None;
        loop {
            let flow = match met.take() {
                Some(c) => Flow::Conflict(c),
                None => self.propagate(),
            };
            match flow {
                Flow::Spent => return Ok(Witness::Unknown),
                Flow::Conflict(c) => {
                    // Every conflict counts, the one that closes a refutation included: as
                    // in the kernel, a refutation costs no more conflicts than the limit.
                    if self.m.conflicts >= self.budget.conflicts {
                        if self.lim.is_empty() {
                            // Not recorded: the next solve must meet it again.
                            self.qhead = 0;
                        }
                        return Ok(Witness::Unknown);
                    }
                    self.m.conflicts += 1;
                    if self.lim.is_empty() {
                        self.ok = false;
                        return Ok(self.refuted(vec![]));
                    }
                    since += 1;
                    let (learnt, back, lbd) = self.analyze(c, assumptions.len() as u32)?;
                    self.cancel(back);
                    if !self.record(&learnt) {
                        return Ok(Witness::Unknown);
                    }
                    if learnt.len() == 1 {
                        self.enqueue(learnt[0], NONE);
                    } else {
                        let assert = learnt[0];
                        let i = self.attach(Clause {
                            lits: learnt,
                            learnt: true,
                            lbd,
                        });
                        self.enqueue(assert, i);
                    }
                    self.inc /= 0.95;
                }
                Flow::Quiet => {
                    if since >= luby(round) * RESTART_UNIT {
                        round += 1;
                        since = 0;
                        self.m.restarts += 1;
                        // The assumptions are the same after a restart: keep them in place.
                        self.cancel(assumptions.len());
                        if self.learnts >= self.max_learnts {
                            self.cancel(0);
                            self.reduce();
                            if !self.ok {
                                return Ok(self.refuted(vec![]));
                            }
                        }
                        continue;
                    }
                    let mut next = 0i32;
                    while self.lim.len() < assumptions.len() {
                        let p = assumptions[self.lim.len()];
                        match self.value(p) {
                            1 => self.lim.push(self.trail.len()),
                            -1 => {
                                let core = self.failed_core(p);
                                return Ok(self.refuted(core));
                            }
                            _ => {
                                next = p;
                                break;
                            }
                        }
                    }
                    if next == 0 && self.branching != Branching::Activity {
                        self.m.steps += 1;
                        if self.trail.len() == self.vars() {
                            return Ok(Witness::Model(
                                self.val[1..].iter().map(|x| *x > 0).collect(),
                            ));
                        }
                        if self.m.decisions >= self.budget.decisions || self.spent() {
                            return Ok(Witness::Unknown);
                        }
                        let width = match self.branching {
                            Branching::Lookahead { width } => width as usize,
                            _ => 0,
                        };
                        match self.choose(width)? {
                            Choice::Spent => return Ok(Witness::Unknown),
                            Choice::Conflict(c) => {
                                self.m.decisions += 1;
                                met = Some(c);
                                continue;
                            }
                            Choice::Literal(l) => {
                                self.m.decisions += 1;
                                next = l;
                            }
                        }
                    } else if next == 0 {
                        self.m.steps += 1;
                        let free = loop {
                            match self.heap_pop() {
                                None => break None,
                                Some(v) if self.val[v as usize] == 0 => break Some(v),
                                Some(_) => self.m.steps += 1,
                            }
                        };
                        let Some(v) = free else {
                            return Ok(Witness::Model(
                                self.val[1..].iter().map(|x| *x > 0).collect(),
                            ));
                        };
                        if self.m.decisions >= self.budget.decisions || self.spent() {
                            self.heap_insert(v);
                            return Ok(Witness::Unknown);
                        }
                        self.m.decisions += 1;
                        next = if self.phase[v as usize] {
                            v as i32
                        } else {
                            -(v as i32)
                        };
                    }
                    self.lim.push(self.trail.len());
                    self.enqueue(next, NONE);
                }
            }
        }
    }

    // ---- cardinality ----

    /// At most `k` of `literals` are true. Sequential counter: `(n - 1) * k` fresh variables.
    pub fn add_at_most(&mut self, literals: &[i32], k: usize) -> Result<(), Error> {
        for &l in literals {
            self.admit(l)?;
        }
        let n = literals.len();
        if k >= n {
            return Ok(());
        }
        if k == 0 {
            for &l in literals {
                self.add_clause(&[-l])?;
            }
            return Ok(());
        }
        // s[i][j]: at least j + 1 of the first i + 1 literals are true.
        let mut s = Vec::with_capacity(n - 1);
        for _ in 0..n - 1 {
            let mut row = Vec::with_capacity(k);
            for _ in 0..k {
                row.push(self.new_var()?);
            }
            s.push(row);
        }
        self.add_clause(&[-literals[0], s[0][0]])?;
        for &beyond in &s[0][1..] {
            self.add_clause(&[-beyond])?;
        }
        for i in 1..n - 1 {
            self.add_clause(&[-literals[i], s[i][0]])?;
            self.add_clause(&[-s[i - 1][0], s[i][0]])?;
            for j in 1..k {
                self.add_clause(&[-literals[i], -s[i - 1][j - 1], s[i][j]])?;
                self.add_clause(&[-s[i - 1][j], s[i][j]])?;
            }
            self.add_clause(&[-literals[i], -s[i - 1][k - 1]])?;
        }
        self.add_clause(&[-literals[n - 1], -s[n - 2][k - 1]])
    }

    /// At least `k` of `literals` are true.
    pub fn add_at_least(&mut self, literals: &[i32], k: usize) -> Result<(), Error> {
        for &l in literals {
            self.admit(l)?;
        }
        if k > literals.len() {
            self.ok = false;
            return Ok(());
        }
        if k == 1 {
            return self.add_clause(literals);
        }
        let negated: Vec<i32> = literals.iter().map(|l| -l).collect();
        self.add_at_most(&negated, literals.len() - k)
    }

    /// Exactly `k` of `literals` are true.
    pub fn add_exactly(&mut self, literals: &[i32], k: usize) -> Result<(), Error> {
        self.add_between(literals, k, k)
    }

    /// Between `min` and `max` of `literals` are true, both ends included. One two-way
    /// counter serves both ends: at most `n * (max + 1)` fresh variables, where a pair of
    /// one-way counters would need `n * (n - min + max)`.
    pub fn add_between(&mut self, literals: &[i32], min: usize, max: usize) -> Result<(), Error> {
        for &l in literals {
            self.admit(l)?;
        }
        let n = literals.len();
        if min > max || min > n {
            self.ok = false;
            return Ok(());
        }
        let max = max.min(n);
        if max == 0 || min == n {
            for &l in literals {
                self.add_clause(&[if max == 0 { -l } else { l }])?;
            }
            return Ok(());
        }
        if min == 0 && max == n {
            return Ok(());
        }
        // row[j]: at least j + 1 of the literals read so far are true, for j < max + 1.
        let tracked = (max + 1).min(n);
        let mut before: Vec<i32> = Vec::new();
        for (i, &x) in literals.iter().enumerate() {
            let mut row = Vec::with_capacity(tracked.min(i + 1));
            for j in 0..tracked.min(i + 1) {
                let count = self.new_var()?;
                // count <=> already[j] or (x and already[j - 1]); a missing entry is a constant.
                let already = before.get(j).copied();
                let one_less = j.checked_sub(1).map(|k| before[k]);
                if let Some(a) = already {
                    self.add_clause(&[-a, count])?;
                }
                match one_less {
                    None => self.add_clause(&[-x, count])?,
                    Some(b) => self.add_clause(&[-x, -b, count])?,
                }
                match (already, one_less) {
                    (Some(a), Some(b)) => {
                        self.add_clause(&[-count, a, x])?;
                        self.add_clause(&[-count, a, b])?;
                    }
                    (Some(a), None) => self.add_clause(&[-count, a, x])?,
                    (None, Some(b)) => {
                        self.add_clause(&[-count, x])?;
                        self.add_clause(&[-count, b])?;
                    }
                    (None, None) => self.add_clause(&[-count, x])?,
                }
                row.push(count);
            }
            before = row;
        }
        if max < n {
            self.add_clause(&[-before[max]])?;
        }
        if min > 0 {
            self.add_clause(&[before[min - 1]])?;
        }
        Ok(())
    }
}

/// One search over a fixed formula: the open-size counterpart of `cdcl_mrv2::solve`.
pub fn solve(
    vars: usize,
    clauses: &[Vec<i32>],
    budget: Budget,
    options: Options,
) -> Result<Attempt, Error> {
    let mut s = Solver::new(options);
    s.reserve(vars)?;
    for c in clauses {
        s.add_clause(c)?;
    }
    s.solve(&[], budget)
}

/// Replay a model: every clause has a true literal, and every assumption holds.
pub fn model_satisfies(clauses: &[Vec<i32>], assumptions: &[i32], model: &[bool]) -> bool {
    let holds = |l: &i32| model.get(var(*l).wrapping_sub(1)) == Some(&(*l > 0));
    clauses.iter().all(|c| c.iter().any(holds)) && assumptions.iter().all(holds)
}

/// Replay a refutation with plain unit propagation, sharing no code with the search:
/// every lemma must follow from the clauses and the lemmas before it, and the last one
/// must negate `core` (be empty for an empty core). `None` when `checks` runs out.
pub fn rup_refutes(
    vars: usize,
    clauses: &[Vec<i32>],
    core: &[i32],
    lemmas: &[Vec<i32>],
    mut checks: u64,
) -> Option<bool> {
    rup_replay(vars, clauses, core, lemmas, &mut checks)
}

/// [`rup_refutes`], leaving in `checks` what the replay did not spend.
pub fn rup_replay(
    vars: usize,
    clauses: &[Vec<i32>],
    core: &[i32],
    lemmas: &[Vec<i32>],
    checks: &mut u64,
) -> Option<bool> {
    let fits = |c: &Vec<i32>| c.iter().all(|&l| l != 0 && l != i32::MIN && var(l) <= vars);
    let tidy = |c: &[i32]| {
        let mut c = c.to_vec();
        c.sort_unstable();
        c.dedup();
        c
    };
    let closing = tidy(&core.iter().map(|l| -l).collect::<Vec<_>>());
    let Some(last) = lemmas.last() else {
        return Some(false);
    };
    if tidy(last) != closing || !clauses.iter().all(fits) || !lemmas.iter().all(fits) {
        return Some(false);
    }
    let mut replay = Replay {
        db: vec![],
        watch: vec![vec![]; 2 * (vars + 1)],
        value: vec![0; vars + 1],
        trail: vec![],
        refuted: false,
        checks,
    };
    for c in clauses {
        replay.admit(c)?;
    }
    for lemma in lemmas {
        if !replay.refuted && !replay.follows(lemma)? {
            return Some(false);
        }
        replay.admit(lemma)?;
    }
    Some(true)
}

/// The checker's own state: its clauses, two watches each, and the facts that unit
/// propagation gives. Facts are permanent; what a lemma's trial assigns is undone.
struct Replay<'c> {
    db: Vec<Vec<i32>>,
    watch: Vec<Vec<usize>>,
    value: Vec<i8>,
    trail: Vec<i32>,
    refuted: bool,
    checks: &'c mut u64,
}

impl Replay<'_> {
    fn read(&self, l: i32) -> i8 {
        if l > 0 {
            self.value[var(l)]
        } else {
            -self.value[var(l)]
        }
    }
    fn assign(&mut self, l: i32) {
        self.value[var(l)] = if l > 0 { 1 } else { -1 };
        self.trail.push(l);
    }

    /// Propagate the trail from `from`. True on a conflict.
    fn run(&mut self, from: usize) -> Option<bool> {
        let mut at = from;
        while at < self.trail.len() {
            let falsified = -self.trail[at];
            at += 1;
            let mut list = std::mem::take(&mut self.watch[idx(falsified)]);
            let (mut next, mut kept, mut conflict) = (0, 0, false);
            while next < list.len() && !conflict {
                let ci = list[next];
                next += 1;
                *self.checks = self.checks.checked_sub(1)?;
                if self.db[ci][0] == falsified {
                    self.db[ci].swap(0, 1);
                }
                let other = self.db[ci][0];
                if self.read(other) > 0 {
                    list[kept] = ci;
                    kept += 1;
                    continue;
                }
                let len = self.db[ci].len();
                *self.checks = self.checks.checked_sub(len as u64)?;
                if let Some(k) = (2..len).find(|&k| self.read(self.db[ci][k]) >= 0) {
                    self.db[ci].swap(1, k);
                    let moved = self.db[ci][1];
                    self.watch[idx(moved)].push(ci);
                    continue;
                }
                list[kept] = ci;
                kept += 1;
                if self.read(other) < 0 {
                    conflict = true;
                } else {
                    self.assign(other);
                }
            }
            list.copy_within(next.., kept);
            list.truncate(kept + list.len() - next);
            self.watch[idx(falsified)] = list;
            if conflict {
                return Some(true);
            }
        }
        Some(false)
    }

    /// Add a clause to the database and extend the permanent facts.
    fn admit(&mut self, c: &[i32]) -> Option<()> {
        let mut c = c.to_vec();
        c.sort_unstable();
        c.dedup();
        *self.checks = self.checks.checked_sub(c.len() as u64 + 1)?;
        if self.refuted || c.iter().any(|&l| c.binary_search(&-l).is_ok()) {
            return Some(());
        }
        // Watches go on literals that are not false, when there are any.
        c.sort_by_key(|&l| self.read(l) < 0);
        let open = c.iter().filter(|&&l| self.read(l) >= 0).count();
        if open == 0 {
            self.refuted = true;
        } else if open == 1 && self.read(c[0]) == 0 {
            let from = self.trail.len();
            self.assign(c[0]);
            self.refuted = self.run(from)?;
        }
        if c.len() >= 2 {
            self.watch[idx(c[0])].push(self.db.len());
            self.watch[idx(c[1])].push(self.db.len());
            self.db.push(c);
        }
        Some(())
    }

    /// Reverse unit propagation: assuming the lemma false must end in a conflict.
    fn follows(&mut self, lemma: &[i32]) -> Option<bool> {
        let from = self.trail.len();
        let mut conflict = false;
        for &l in lemma {
            match self.read(l) {
                1 => conflict = true,
                0 => self.assign(-l),
                _ => {}
            }
        }
        *self.checks = self.checks.checked_sub(lemma.len() as u64 + 1)?;
        let conflict = conflict || self.run(from)?;
        for k in from..self.trail.len() {
            self.value[var(self.trail[k])] = 0;
        }
        self.trail.truncate(from);
        Some(conflict)
    }
}

#[cfg(test)]
mod tests;
