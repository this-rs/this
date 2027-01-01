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
//! - the search is built for size: clauses side by side in one array, activity heap, saved
//!   and target phases, Luby restarts, learned clause minimisation and a learned-clause
//!   database that is reduced as it grows, by what the clauses are used for;
//! - counts (`at most k of these literals`) are written on request, sums of weighted literals
//!   and whole numbers ([`Number`]) are added up by the search itself, parities
//!   ([`Solver::add_xor`], or found in the clauses by [`Solver::detect_xors`]) are propagated
//!   as parities instead of the clauses that spell them out, and a [`Rule`] can say
//!   what clauses cannot, such as being in one piece ([`crate::reach`]);
//! - on a small hard formula the decisions can be picked by looking at the formula as it
//!   stands instead of at past conflicts ([`Branching`]);
//! - learned clauses are vivified as the search goes ([`Options::vivify`]): now and then,
//!   back at no decision, a clause is tested against the rest of the database and replaced
//!   by the shorter clause the test proves, for a counted share of the work.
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
    /// Clauses vivification shortened.
    pub vivified: u64,
    /// Clauses a vivification round tested, and literals those tests removed.
    pub vivify_tested: u64,
    pub vivify_removed: u64,
    /// Steps spent inside vivification rounds, of `steps`.
    pub vivify_steps: u64,
    /// Rounds of vivification run.
    pub vivify_rounds: u64,
    /// Variables probed, facts probing proved, steps it spent, rounds it ran.
    pub probed: u64,
    pub probe_facts: u64,
    pub probe_steps: u64,
    pub probe_rounds: u64,
}

// A descent owns its solver. Unlike a resumable solve it can stop in the middle
// of a propagation, an analysis or a collection and discard the unfinished state.
#[derive(Debug)]
enum Halt {
    Steps,
    Failed(Error),
}

impl From<Error> for Halt {
    fn from(e: Error) -> Self {
        Self::Failed(e)
    }
}

impl Metrics {
    // Pay before using a batch. If only a prefix fits, it uses the remaining
    // allowance and cannot establish a fact. Ordinary incremental solves keep
    // their original checkpoints and compile to a plain addition.
    #[inline]
    fn charge<const STRICT: bool>(&mut self, limit: u64, cost: u64) -> Result<(), Halt> {
        if STRICT && cost > limit - self.steps {
            self.steps = limit;
            return Err(Halt::Steps);
        }
        self.steps += cost;
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Witness {
    /// One value per variable, variable `v` at index `v - 1`.
    Model(Vec<bool>),
    /// No model under the assumptions of this solve. `core` is a subset of them that cannot
    /// hold together; it is empty when the clauses alone are contradictory. `lemmas`, when
    /// the proof log is on, are addition-only RUP steps since the solver was created, from
    /// the clauses and [`Solver::axioms`]; the last one negates `core` (the empty clause for an empty core). Not general DRAT.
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

/// How learned-clause vivification is scheduled; see [`Options::vivify`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Vivify {
    /// No round ever runs.
    Off,
    /// The historical schedule: a round every `1000 * (rounds + 1)` conflicts, spending
    /// up to half the steps the search spent since the round before, whatever the last
    /// rounds proved. Kept so the adaptive schedule can be measured against it.
    Fixed,
    /// The schedule follows what the rounds prove: a round that shortens little for the
    /// steps it spends makes the next one wait longer and spend a smaller share, down to
    /// a floor where rounds are rare and cheap; a round that pays restores the share.
    /// The first round also waits in proportion to the size of the formula.
    #[default]
    Adaptive,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Options {
    /// Deterministic diversification of the initial order and phases. Same seed, same search.
    pub seed: u64,
    /// Literals the proof log may hold; 0 turns the log off. With the log on, a search that
    /// would exceed it ends with `Unknown`, as in the kernel.
    pub proof_literals: u64,
    pub branching: Branching,
    /// Vivify learned clauses during the search: now and then, back at no decision, each
    /// learned clause not yet tested is tried against the rest of the database — the
    /// negations of its literals are propagated in turn, and a conflict, or a literal the
    /// earlier negations already force, proves a shorter clause, which replaces it. A
    /// round spends at most half the steps the search spent since the round before,
    /// counted in the same budget; it counts no conflict and no decision. A shortened
    /// clause is recorded in the proof log like a learned one, in the form reverse unit
    /// propagation replays. No round runs on a formula of few given clauses, nor under
    /// assumptions, sums or rules, where a clause proved here would not hold everywhere
    /// it is kept. Parities do not stop a round: one found in the clauses is implied by
    /// them, and one added with [`Solver::add_xor`] is kept like a clause — except with
    /// the proof log on, where a clause a round proves through an added parity would
    /// need axioms the round does not record, so no round runs then. The schedule of
    /// the rounds is [`Vivify`].
    pub vivify: Vivify,
    /// Probe variables during the search: now and then, back at no decision, the most
    /// active open variables are tried both ways by unit propagation, for a counted
    /// share of the work. A try that conflicts proves the opposite literal a fact
    /// (a failed literal); a literal both tries force is a fact too. Facts are
    /// recorded in the proof log as unit lemmas, which reverse unit propagation
    /// replays. No round runs on a formula of few given clauses, nor under
    /// assumptions, sums or rules, where a fact proved here would not hold
    /// everywhere it is kept; with the proof log on, none runs over parities added
    /// with [`Solver::add_xor`] either, for the same reason as vivification.
    /// No round runs on the strictly metered descent path.
    /// On by default: on the circuit bench it proves facts for a counted
    /// fraction of a percent of the steps and cuts the rest (see
    /// `docs/solveur-ecdlp.md`).
    pub probe: bool,
    /// Find the parities the clauses spell out ([`Solver::detect_xors`]) before a solve,
    /// once clauses have been added since the last one, and keep each as a parity
    /// instead of its four clauses. Off by default: without it, a parity is kept only
    /// when asked for. The scan itself is not counted in the steps, like a call to
    /// [`Solver::detect_xors`] between solves. The strictly metered descent path
    /// does not run this unmetered scan.
    pub detect_xors: bool,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            seed: 0,
            proof_literals: 0,
            branching: Branching::Activity,
            vivify: Vivify::Adaptive,
            probe: true,
            detect_xors: false,
        }
    }
}

/// A literal inside the solver: twice its variable, plus one when negated. `l ^ 1` is its
/// opposite. The public functions speak signed integers.
type Lit = u32;

/// The first round of forgetting comes after this many conflicts, each next one after as many
/// more than the one before.
const REDUCE_UNIT: u64 = 300;
/// The rules that read the formula learn little and slowly: they forget at this pace.
const READING_REDUCE_UNIT: u64 = 4_000;
/// Between two questions to the rules, the search does this many times the work they took.
const ASK_SHARE: u64 = 4;

/// Words before the literals of a clause in the arena: its length, then what is known of it.
const HEAD: usize = 2;
const LEARNT: u32 = 1;
/// The clause took part in a conflict since the last reduction (two rounds for a close one).
const USED: u32 = 0b110;
const USED_SHIFT: u32 = 1;
const GONE: u32 = 0b1000;
const LBD_SHIFT: u32 = 4;
/// Already vivified once: a clause is tested once, when it has survived to a round.
/// Above the distance, which stays far below it.
const VIVIFIED: u32 = 1 << 30;
/// Conflicts before the first vivification round; each next round waits as many more.
const VIVIFY_UNIT: u64 = 1_000;
/// A round may spend a step for this many steps of search since the round before.
const VIVIFY_SHARE: u64 = 2;
/// The adaptive schedule starts at this share divisor and moves between the two bounds
/// by what the rounds prove; its wait likewise, in conflicts.
const VIVIFY_FIRST_SHARE: u64 = 16;
const VIVIFY_MAX_SHARE: u64 = 64;
const VIVIFY_MAX_WAIT: u64 = 64_000;
/// Given clauses below which no probing round runs, as for vivification.
const PROBE_MIN_GIVEN: usize = 4096;
/// Variables one probing round tries at most, and the share bounds it moves between.
const PROBE_CANDIDATES: usize = 1024;
const PROBE_FIRST_SHARE: u64 = 16;
const PROBE_MIN_SHARE: u64 = 8;
const PROBE_MAX_SHARE: u64 = 64;
const PROBE_MAX_WAIT: u64 = 64_000;
/// Given clauses below which no round runs. Measured on the families of the bench and
/// on circuit formulas of tens of thousands of clauses: on the small ones a round costs
/// more than the clauses it proves — it gives up the decision prefix a reusable restart
/// keeps, and the learned database it churns is most of the formula — while on the
/// large ones the same rounds cut conflicts and steps by a fifth to a third.
const VIVIFY_MIN_GIVEN: usize = 4096;

#[derive(Clone, Copy)]
struct Watch {
    clause: u32,
    blocker: Lit,
}

/// A reason with this bit is a sum of `linears`, not a clause of the arena.
const SUM: u32 = 1 << 31;
/// A reason with this bit is a parity of `xors`, not a clause of the arena.
const XOR: u32 = 1 << 30;

/// A whole number the search picks between two bounds: one variable per value but the
/// lowest, `at_least(v)`, each implied by the next.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Number {
    first: i32,
    pub min: i64,
    pub max: i64,
}

impl Number {
    /// A number over variables the caller laid out: `first` stands for "`min + 1` or more",
    /// the next one for "`min + 2` or more", and so on. The caller adds the clauses that make
    /// each imply the one before.
    pub fn over(first: i32, min: i64, max: i64) -> Self {
        Self { first, min, max }
    }
    /// The literal "this number is `v` or more"; `None` when it is always true or always
    /// false (then `v > max`).
    pub fn at_least(&self, v: i64) -> Option<i32> {
        (v > self.min && v <= self.max).then(|| self.first + (v - self.min - 1) as i32)
    }
    /// Its value in a model.
    pub fn read(&self, model: &[bool]) -> i64 {
        let first = self.first as usize - 1;
        let steps = (self.max - self.min) as usize;
        self.min + model[first..first + steps].iter().filter(|x| **x).count() as i64
    }
}

/// What a sum adds up: a literal counts for 1 when it holds, a number for its value.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Term {
    Literal(i32),
    Number(Number),
}

/// A term with a positive weight: `span` literals, `step` apart, that hold in this order
/// (one for a literal, the values of a number for a number), and how many hold by now.
struct Part {
    weight: i64,
    lit: Lit,
    step: i32,
    span: u32,
    held: u32,
}

impl Part {
    fn nth(&self, i: u32) -> Lit {
        (self.lit as i32 + i as i32 * self.step) as Lit
    }
    /// The place of a literal in it.
    fn rank(&self, l: Lit) -> Option<u32> {
        let far = l as i32 - self.lit as i32;
        if self.step == 0 {
            return (far == 0).then_some(0);
        }
        let k = far / self.step;
        (far % self.step == 0 && (0..self.span as i32).contains(&k)).then_some(k as u32)
    }
}

/// `parts` add up to at most `bound`, when `guard` holds (0 when there is none).
struct Linear {
    parts: Vec<Part>,
    bound: i64,
    sum: i64,
    guard: Lit,
    source: usize,
    /// What the bound asked for differs by from the one kept here.
    shift: i64,
}

/// The literals of `lits` hold an odd number of times exactly when `rhs`: parity, kept as
/// the trail grows. `held` of them have a value the search has counted, and `parity` is
/// whether an odd number of those hold.
struct Xor {
    lits: Vec<Lit>,
    rhs: bool,
    parity: bool,
    held: usize,
    source: usize,
}

/// Where a clause that is neither given nor learned comes from, by order of addition: the
/// sum of the n-th [`Solver::add_linear`], the parity of the n-th [`Solver::add_xor`] or
/// [`Solver::detect_xors`] find, or the n-th rule of the solve.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Source {
    Sum(usize),
    Xor(usize),
    Rule(usize),
}

struct Log {
    axioms: Vec<(Source, Vec<i32>)>,
    lemmas: Vec<Vec<i32>>,
    literals: u64,
    cap: u64,
}

/// The values the search has given so far, as a [`Rule`] sees them.
pub struct Values<'a> {
    val: &'a [i8],
    steps: std::cell::Cell<u64>,
}

impl Values<'_> {
    /// 1 when the literal holds, -1 when its opposite does, 0 when nothing is said yet.
    pub fn of(&self, literal: i32) -> i8 {
        self.val[idx(literal)]
    }
    /// Count work done by the rule in the budget of the solve.
    pub fn spend(&self, steps: u64) {
        self.steps.set(self.steps.get() + steps);
    }
}

/// A rule that would take too many clauses to write out in advance, checked while the search
/// runs: it hands over the clauses it implies as the search comes to break them.
pub trait Rule {
    /// Push clauses that every assignment obeying the rule satisfies, each with no true
    /// literal and at most one open one under `values`; the solver keeps them. When every
    /// variable has a value, push at least one if the rule is broken. Before that, it is
    /// free to say nothing.
    fn check(&mut self, values: &Values, broken: &mut Vec<Vec<i32>>);

    /// After a check that broke nothing: literals worth deciding next, in order, if the rule
    /// has an idea of how to be obeyed. They only guide the search.
    fn suggest(&mut self, values: &Values) -> Vec<i32> {
        let _ = values;
        vec![]
    }

    /// Whether it would rather be asked again as soon as its suggestions are used up than
    /// leave the next decisions to the search.
    fn insists(&self) -> bool {
        false
    }
}

enum Flow {
    Quiet,
    Conflict(u32),
    Spent,
}

#[derive(Debug, PartialEq, Eq)]
enum Vivified {
    Done,
    Refuted,
    Unknown,
}

enum Choice {
    Literal(Lit),
    /// A try ran into this clause; the trail holds the try as a decision.
    Conflict(u32),
    Spent,
}

pub struct Solver {
    /// Every clause, one after the other: `HEAD` words, then its literals.
    arena: Vec<u32>,
    given: Vec<u32>,
    learnts: Vec<u32>,
    /// Watch lists, by the literal whose truth makes the clause worth a look: longer clauses,
    /// and those of two literals, whose other literal must then hold.
    watches: Vec<Vec<Watch>>,
    pairs: Vec<Vec<Watch>>,
    linears: Vec<Linear>,
    /// Sums asked for, the ones that can never be passed included.
    sums: usize,
    xors: Vec<Xor>,
    /// Parities asked for or found, the ones a contradiction made moot included.
    xor_count: usize,
    /// Per literal, the parities its variable takes part in, and whether the literal is the
    /// one the parity names (the opposite holds exactly when that one does not).
    xor_uses: Vec<Vec<(u32, bool)>>,
    /// A parity was asked for, not only found in the clauses: with the proof log on,
    /// vivification rounds stay off (see [`Options::vivify`]).
    xors_added: bool,
    detect_xors: bool,
    /// Clauses were added since the parities in them were last looked for.
    detect_pending: bool,
    /// Per literal, the sums it takes part in, and as which part (`NONE` for the guard).
    uses: Vec<Vec<(u32, u32)>>,
    /// How many literals of the trail the sums have counted.
    tallied: usize,
    /// Where each variable stands on the trail.
    place: Vec<u32>,
    /// Per literal: 1 true, -1 false, 0 open.
    val: Vec<i8>,
    level: Vec<u32>,
    reason: Vec<u32>,
    trail: Vec<Lit>,
    lim: Vec<usize>,
    qhead: usize,
    /// The assumptions of the last solve whose levels the trail still holds, in order: a
    /// solve that begins with the same ones starts from there.
    kept: Vec<Lit>,
    /// [`Self::keep_assumptions`] was asked for.
    keeping: bool,
    /// A search is under way: what comes in now comes from it.
    searching: bool,
    /// Facts already taken out of the clauses.
    cleaned: usize,
    activity: Vec<f64>,
    inc: f64,
    heap: Vec<u32>,
    pos: Vec<u32>,
    phase: Vec<bool>,
    /// The values of the longest trail this solve saw without a conflict: tried before the
    /// saved ones. 0: none.
    target: Vec<i8>,
    target_size: usize,
    seen: Vec<bool>,
    /// Literals found not to be redundant while one clause is minimised.
    kept_out: Vec<bool>,
    bumped: Vec<u32>,
    stale: bool,
    ok: bool,
    seed: u64,
    branching: Branching,
    /// Per literal, the given clauses that hold it. Built when a lookahead needs it.
    occurrences: Vec<Vec<u32>>,
    indexed: bool,
    log: Option<Log>,
    vivify: Vivify,
    /// Conflicts at which to vivify again, rounds done, and the steps of this solve at the
    /// end of the last round, which the next round's share is counted from.
    vivify_at: u64,
    vivify_rounds: u64,
    vivify_mark: u64,
    /// Adaptive schedule: conflicts to wait before the next round, and the share of the
    /// steps since the last round the next one may spend, as a divisor.
    vivify_wait: u64,
    vivify_share: u64,
    /// The round running: its first step, and what it has tested and proved so far.
    round_start: u64,
    round_tested: u64,
    round_shortened: u64,
    round_removed: u64,
    probe: bool,
    /// Conflicts at which to probe again, rounds done, steps of this solve at the end
    /// of the last round, wait and share divisor of the next round.
    probe_at: u64,
    probe_rounds: u64,
    probe_mark: u64,
    probe_wait: u64,
    probe_share: u64,
    /// Round in which each variable was last probed, and a stamp per literal for
    /// intersecting what the two tries of a variable force.
    probed_in: Vec<u64>,
    probe_stamp: Vec<u32>,
    probe_stamps: u32,
    /// Conflicts since the solver was created, and at how many to forget clauses again.
    conflicts: u64,
    reduce_at: u64,
    reductions: u64,
    /// What the rules would decide, and the first of it that may still be open. A conflict
    /// starts it over: what it undid is still worth deciding.
    ideas: Vec<Lit>,
    idea: usize,
    m: Metrics,
    budget: Budget,
}

fn var(l: i32) -> usize {
    l.unsigned_abs() as usize
}
fn idx(l: i32) -> usize {
    2 * var(l) + usize::from(l < 0)
}
fn inner(l: i32) -> Lit {
    idx(l) as Lit
}
fn outer(l: Lit) -> i32 {
    let v = (l >> 1) as i32;
    if l & 1 == 1 { -v } else { v }
}
fn of(l: Lit) -> usize {
    (l >> 1) as usize
}
fn literal(v: usize, positive: bool) -> Lit {
    2 * v as Lit + Lit::from(!positive)
}
fn mix(mut x: u64) -> u64 {
    x = x.wrapping_add(0x9E37_79B9_7F4A_7C15);
    x = (x ^ (x >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    x ^ (x >> 31)
}
/// The `Residual` weight of a variable, from the weights of its two signs.
fn heft(weight: &[u64], v: usize) -> u64 {
    let (pos, neg) = (weight[2 * v], weight[2 * v + 1]);
    pos.saturating_mul(neg)
        .saturating_add(pos)
        .saturating_add(neg)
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
            arena: vec![],
            given: vec![],
            learnts: vec![],
            watches: vec![vec![], vec![]],
            pairs: vec![vec![], vec![]],
            linears: vec![],
            sums: 0,
            xors: vec![],
            xor_count: 0,
            xor_uses: vec![vec![], vec![]],
            xors_added: false,
            detect_xors: options.detect_xors,
            detect_pending: options.detect_xors,
            uses: vec![vec![], vec![]],
            tallied: 0,
            place: vec![0],
            val: vec![0, 0],
            level: vec![0],
            reason: vec![NONE],
            trail: vec![],
            lim: vec![],
            qhead: 0,
            kept: vec![],
            keeping: false,
            searching: false,
            cleaned: 0,
            activity: vec![0.],
            inc: 1.,
            heap: vec![],
            pos: vec![NONE],
            phase: vec![false],
            target: vec![0],
            target_size: 0,
            seen: vec![false],
            kept_out: vec![false],
            bumped: vec![],
            stale: false,
            ok: true,
            seed: options.seed,
            branching: options.branching,
            occurrences: vec![],
            indexed: false,
            vivify: options.vivify,
            vivify_at: VIVIFY_UNIT,
            vivify_rounds: 0,
            vivify_mark: 0,
            vivify_wait: VIVIFY_UNIT,
            vivify_share: VIVIFY_FIRST_SHARE,
            round_start: 0,
            round_tested: 0,
            round_shortened: 0,
            round_removed: 0,
            probe: options.probe,
            probe_at: 2 * VIVIFY_UNIT,
            probe_rounds: 0,
            probe_mark: 0,
            probe_wait: 2 * VIVIFY_UNIT,
            probe_share: PROBE_FIRST_SHARE,
            probed_in: vec![0],
            probe_stamp: vec![0, 0],
            probe_stamps: 0,
            log: (options.proof_literals > 0).then(|| Log {
                axioms: vec![],
                lemmas: vec![],
                literals: 0,
                cap: options.proof_literals,
            }),
            conflicts: 0,
            reduce_at: match options.branching {
                Branching::Activity => REDUCE_UNIT,
                _ => READING_REDUCE_UNIT,
            },
            reductions: 0,
            ideas: vec![],
            idea: 0,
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
        self.level.len() - 1
    }

    /// A fresh variable, as its positive literal.
    pub fn new_var(&mut self) -> Result<i32, Error> {
        let v = self.level.len();
        if v >= (i32::MAX / 2) as usize {
            return Err(Error::InvalidInput);
        }
        let draw = if self.seed == 0 {
            0
        } else {
            mix(self.seed ^ (v as u64).wrapping_mul(0xD6E8_FEB8_6659_FD93))
        };
        self.val.extend([0, 0]);
        self.level.push(0);
        self.reason.push(NONE);
        // A seed only breaks the initial ties: below one clause occurrence (0.01).
        self.activity
            .push((draw >> 11) as f64 * (1e-3 / (1u64 << 53) as f64));
        self.phase.push(draw & 1 == 1);
        self.target.push(0);
        self.seen.push(false);
        self.kept_out.push(false);
        self.probed_in.push(0);
        self.probe_stamp.extend([0, 0]);
        self.pos.push(NONE);
        self.watches.extend([vec![], vec![]]);
        self.pairs.extend([vec![], vec![]]);
        self.uses.extend([vec![], vec![]]);
        self.xor_uses.extend([vec![], vec![]]);
        self.place.push(0);
        self.indexed = false;
        self.heap_insert(v as u32);
        Ok(v as i32)
    }

    /// Make sure variables `1..=n` exist.
    pub fn reserve(&mut self, n: usize) -> Result<(), Error> {
        // Room for all of them at once: a small question is mostly making its variables.
        let more = n.saturating_sub(self.vars());
        self.val.reserve(2 * more);
        self.level.reserve(more);
        self.reason.reserve(more);
        self.activity.reserve(more);
        self.phase.reserve(more);
        self.target.reserve(more);
        self.seen.reserve(more);
        self.kept_out.reserve(more);
        self.pos.reserve(more);
        self.heap.reserve(more);
        self.place.reserve(more);
        for lists in [&mut self.watches, &mut self.pairs] {
            lists.reserve(2 * more);
        }
        self.uses.reserve(2 * more);
        self.xor_uses.reserve(2 * more);
        while self.vars() < n {
            self.new_var()?;
        }
        Ok(())
    }

    /// The value a variable takes when the search has to choose one.
    pub fn prefer(&mut self, literal: i32) -> Result<(), Error> {
        self.admit(literal)?;
        self.phase[var(literal)] = literal > 0;
        self.target[var(literal)] = 0;
        Ok(())
    }

    fn admit(&self, l: i32) -> Result<(), Error> {
        if l == 0 || l == i32::MIN || var(l) > self.vars() {
            Err(Error::InvalidInput)
        } else {
            Ok(())
        }
    }

    fn value(&self, l: Lit) -> i8 {
        self.val[l as usize]
    }

    /// Add a clause over existing variables. Duplicates are dropped, a tautology is ignored.
    pub fn add_clause(&mut self, clause: &[i32]) -> Result<(), Error> {
        for &l in clause {
            self.admit(l)?;
        }
        if !self.ok {
            return Ok(());
        }
        let mut c: Vec<Lit> = clause.iter().map(|&l| inner(l)).collect();
        c.sort_unstable();
        c.dedup();
        if c.windows(2).any(|w| w[0] ^ 1 == w[1]) {
            return Ok(());
        }
        // Occurrences seed the order; the heap is rebuilt once, at the next solve.
        for &l in &c {
            self.activity[of(l)] += 0.01;
        }
        self.stale = true;
        // A trail kept from the last solve goes: below, every assignment is a fact.
        self.forget_trail();
        if c.iter().any(|&l| self.value(l) > 0) {
            return Ok(());
        }
        c.retain(|&l| self.value(l) == 0);
        match c.len() {
            0 => self.ok = false,
            1 => self.enqueue(c[0], NONE),
            _ => {
                self.indexed = false;
                self.detect_pending = self.detect_xors;
                self.attach(&c, None);
            }
        }
        Ok(())
    }

    /// A constraint comes in on a trail at the facts, or from the search under way: never
    /// over assumptions kept from the last solve ([`Self::keep_assumptions`]), where it
    /// would be read against values that are not facts. An operation that adds or changes
    /// one between two solves lets go of the trail first; this stops, in a debug build,
    /// the one that forgot.
    fn at_the_facts(&self) {
        debug_assert!(
            self.searching || self.lim.is_empty(),
            "a constraint came in over kept assumptions: forget_trail() first"
        );
    }

    /// Store a clause and watch its first two literals. A learned one comes with its distance.
    fn attach(&mut self, c: &[Lit], lbd: Option<u32>) -> u32 {
        if lbd.is_none() {
            self.at_the_facts();
        }
        let at = self.arena.len() as u32;
        self.arena.push(c.len() as u32);
        self.arena.push(match lbd {
            None => 0,
            Some(lbd) => LEARNT | 1 << USED_SHIFT | lbd << LBD_SHIFT,
        });
        self.arena.extend_from_slice(c);
        if lbd.is_some() {
            self.learnts.push(at);
        } else {
            self.given.push(at);
        }
        self.watch(at);
        at
    }

    fn watch(&mut self, at: u32) {
        let (len, a, b) = (
            self.arena[at as usize],
            self.arena[at as usize + HEAD],
            self.arena[at as usize + HEAD + 1],
        );
        let lists = if len == 2 {
            &mut self.pairs
        } else {
            &mut self.watches
        };
        lists[a as usize ^ 1].push(Watch {
            clause: at,
            blocker: b,
        });
        lists[b as usize ^ 1].push(Watch {
            clause: at,
            blocker: a,
        });
    }

    fn lits(&self, at: u32) -> &[Lit] {
        let at = at as usize;
        &self.arena[at + HEAD..at + HEAD + self.arena[at] as usize]
    }

    fn enqueue(&mut self, l: Lit, reason: u32) {
        let v = of(l);
        self.val[l as usize] = 1;
        self.val[l as usize ^ 1] = -1;
        self.level[v] = self.lim.len() as u32;
        self.reason[v] = reason;
        self.place[v] = self.trail.len() as u32;
        self.trail.push(l);
    }

    // ---- sums ----

    /// A number between `min` and `max`, both included.
    pub fn new_number(&mut self, min: i64, max: i64) -> Result<Number, Error> {
        let span = max.checked_sub(min).ok_or(Error::InvalidInput)?;
        if !(0..1 << 24).contains(&span) {
            return Err(Error::InvalidInput);
        }
        let first = self.vars() as i32 + 1;
        for i in 0..span {
            let v = self.new_var()?;
            if i > 0 {
                self.add_clause(&[-v, v - 1])?;
            }
        }
        Ok(Number { first, min, max })
    }

    /// `weight * term`, summed, is at most `bound` — only when `guard` holds, if there is
    /// one. The search adds up by itself: no variable and no clause is written. With the
    /// proof log on, the clauses it stands for are listed as they are used ([`Self::axioms`]).
    /// Returns its place among the sums added.
    pub fn add_linear(
        &mut self,
        terms: &[(i64, Term)],
        bound: i64,
        guard: Option<i32>,
    ) -> Result<usize, Error> {
        if let Some(g) = guard {
            self.admit(g)?;
        }
        self.forget_trail();
        // Everything on the scale of what adds to the sum: from the least it can be, up.
        let asked = i128::from(bound);
        let mut bound = i128::from(bound);
        let mut total = 0i128;
        let mut parts = vec![];
        for &(weight, term) in terms {
            let size = weight.unsigned_abs() as i64;
            if weight == i64::MIN {
                return Err(Error::InvalidInput);
            }
            let (lit, step, span) = match term {
                Term::Literal(l) => {
                    self.admit(l)?;
                    if weight < 0 {
                        bound += i128::from(size);
                    }
                    (inner(if weight < 0 { -l } else { l }), 0, 1)
                }
                Term::Number(n) => {
                    let span = (n.max - n.min) as u32;
                    bound -=
                        i128::from(weight) * i128::from(if weight < 0 { n.max } else { n.min });
                    if span > 0 {
                        self.admit(n.first + span as i32 - 1)?;
                    }
                    if weight < 0 {
                        (inner(-(n.first + span as i32 - 1)), -2, span)
                    } else {
                        (inner(n.first), 2, span)
                    }
                }
            };
            if size > 0 && span > 0 {
                total += i128::from(size) * i128::from(span);
                parts.push(Part {
                    weight: size,
                    lit,
                    step,
                    span,
                    held: 0,
                });
            }
        }
        if total > i128::from(i64::MAX / 4) {
            return Err(Error::InvalidInput);
        }
        self.sums += 1;
        if !self.ok || bound >= total {
            return Ok(self.sums - 1);
        }
        let shift = i64::try_from(bound - asked).map_err(|_| Error::InvalidInput)?;
        // The heaviest first: the ones that stop fitting first.
        parts.sort_by_key(|p| std::cmp::Reverse(p.weight * i64::from(p.span)));
        let at = self.linears.len() as u32;
        let mut sum = 0;
        for (i, part) in parts.iter_mut().enumerate() {
            for k in 0..part.span {
                let l = part.nth(k);
                self.uses[l as usize].push((at, i as u32));
                self.activity[of(l)] += 0.01;
                if self.val[l as usize] > 0 && (self.place[of(l)] as usize) < self.tallied {
                    part.held += 1;
                    sum += part.weight;
                }
            }
        }
        self.stale = true;
        let guard = guard.map_or(0, inner);
        if guard != 0 {
            self.uses[guard as usize].push((at, NONE));
        }
        self.at_the_facts();
        self.linears.push(Linear {
            parts,
            bound: bound.max(-1) as i64,
            sum,
            guard,
            source: self.sums - 1,
            shift,
        });
        if self.weigh::<false>(at).expect("outside search") != NONE {
            self.justify::<false>(at | SUM, 0).expect("outside search");
            self.ok = false;
        }
        Ok(self.sums - 1)
    }

    /// Bring the bound of a sum down, between two solves: what was learned from the looser
    /// one still holds. False when nothing was done: the bound is not lower, the sum could
    /// never pass the one it had, or a proof log refers to that one.
    pub fn tighten(&mut self, sum: usize, bound: i64) -> bool {
        let Some(at) = self.linears.iter().position(|l| l.source == sum) else {
            return false;
        };
        let bound = bound.saturating_add(self.linears[at].shift).max(-1);
        if self.log.is_some() || bound >= self.linears[at].bound {
            return false;
        }
        self.forget_trail();
        self.at_the_facts();
        self.linears[at].bound = bound;
        if self.ok && self.weigh::<false>(at as u32).expect("outside search") != NONE {
            self.ok = false;
        }
        true
    }

    // ---- parities ----

    /// An odd number of `literals` hold exactly when `rhs`. The search keeps the parity
    /// itself: no clause is written, however many literals there are, where spelling it
    /// out takes twice as many clauses as there are assignments of half of them. With the
    /// proof log on, the clauses it stands for are listed as they are used
    /// ([`Self::axioms`]). Returns its place among the parities added or found.
    pub fn add_xor(&mut self, literals: &[i32], rhs: bool) -> Result<usize, Error> {
        for &l in literals {
            self.admit(l)?;
        }
        self.forget_trail();
        // A variable named twice cancels, or settles the parity when named both ways.
        let mut lits: Vec<Lit> = literals.iter().map(|&l| inner(l)).collect();
        lits.sort_unstable();
        let mut kept: Vec<Lit> = vec![];
        let mut rhs = rhs;
        for l in lits {
            match kept.last() {
                Some(&last) if of(last) == of(l) => {
                    kept.pop();
                    rhs ^= last != l;
                }
                _ => kept.push(l),
            }
        }
        for &l in &kept {
            self.activity[of(l)] += 0.01;
        }
        self.stale = true;
        self.xors_added = true;
        Ok(self.register_xor(kept, rhs))
    }

    /// Keep a parity over distinct variables, counting the values already counted.
    fn register_xor(&mut self, lits: Vec<Lit>, rhs: bool) -> usize {
        self.at_the_facts();
        let source = self.xor_count;
        self.xor_count += 1;
        let at = self.xors.len() as u32;
        let (mut held, mut parity) = (0, false);
        if self.ok {
            for &l in &lits {
                self.xor_uses[l as usize].push((at, true));
                self.xor_uses[l as usize ^ 1].push((at, false));
                // A value the count has not reached yet is counted when it reaches it.
                if self.val[l as usize] != 0 && (self.place[of(l)] as usize) < self.tallied {
                    held += 1;
                    parity ^= self.val[l as usize] > 0;
                }
            }
        }
        self.xors.push(Xor {
            lits,
            rhs,
            parity,
            held,
            source,
        });
        if self.ok && self.weigh_xor::<false>(at).expect("outside search") != NONE {
            self.justify::<false>(at | XOR, 0).expect("outside search");
            self.ok = false;
        }
        source
    }

    /// The parities added or found so far, in the order their [`Source::Xor`] names
    /// them: what a proof checker holds each axiom against, with [`xor_implies`].
    pub fn parities(&self) -> Vec<(Vec<i32>, bool)> {
        self.xors
            .iter()
            .map(|x| (x.lits.iter().map(|&l| outer(l)).collect(), x.rhs))
            .collect()
    }

    /// Find the parities the given clauses already spell out — three variables whose four
    /// clauses forbid the four assignments of one parity, the shape a Tseitin XOR gate
    /// takes — and keep each as a parity instead of its four clauses. The search then
    /// propagates the same values from the same reasons, reading one parity where it read
    /// four clauses; what was seeded from the clauses, the order it decides in first, is
    /// left as the clauses seeded it. Between solves, like [`Self::add_clause`]. Returns
    /// how many were found. With the proof log on, a clause a parity stands for is listed
    /// as an axiom of that parity ([`Self::axioms`]), and the lemmas follow from the
    /// clauses as given and those axioms.
    pub fn detect_xors(&mut self) -> usize {
        self.detect_pending = false;
        if !self.ok {
            return 0;
        }
        self.forget_trail();
        // Ternary given clauses, by their three variables.
        let mut ternary: Vec<([u32; 3], u32, [Lit; 3])> = vec![];
        for &at in &self.given {
            let lits = self.lits(at);
            if lits.len() == 3 {
                let mut lits = [lits[0], lits[1], lits[2]];
                lits.sort_unstable_by_key(|&l| of(l));
                ternary.push((
                    [of(lits[0]) as u32, of(lits[1]) as u32, of(lits[2]) as u32],
                    at,
                    lits,
                ));
            }
        }
        ternary.sort_unstable();
        let mut found: Vec<(Vec<Lit>, bool)> = vec![];
        let mut gone: Vec<u32> = vec![];
        let mut i = 0;
        while i < ternary.len() {
            let mut j = i + 1;
            while j < ternary.len() && ternary[j].0 == ternary[i].0 {
                j += 1;
            }
            let group = &ternary[i..j];
            if group.len() == 4 {
                // The assignment each clause forbids, and its parity. Four distinct
                // forbiddens of one parity are the parity of the other.
                let mut patterns: Vec<[bool; 3]> = group
                    .iter()
                    .map(|&(_, _, lits)| lits.map(|l| l & 1 == 1))
                    .collect();
                patterns.sort_unstable();
                patterns.dedup();
                let parity = |p: &[bool; 3]| p[0] ^ p[1] ^ p[2];
                if patterns.len() == 4 && patterns.iter().all(|p| parity(p) == parity(&patterns[0]))
                {
                    let vars = group[0].0;
                    found.push((
                        vars.iter().map(|&v| literal(v as usize, true)).collect(),
                        !parity(&patterns[0]),
                    ));
                    gone.extend(group.iter().map(|&(_, at, _)| at));
                }
            }
            i = j;
        }
        if found.is_empty() {
            return 0;
        }
        for at in gone {
            self.arena[at as usize + 1] |= GONE;
        }
        // Facts stay facts; their reasons may be among the clauses going away.
        for k in 0..self.trail.len() {
            self.reason[of(self.trail[k])] = NONE;
        }
        self.collect_gone();
        let count = found.len();
        for (lits, rhs) in found {
            self.register_xor(lits, rhs);
        }
        count
    }

    /// Drop the clauses marked `GONE` and rebuild the watches, keeping every other clause
    /// as it stands. Between solves: no reason points into the arena any more.
    fn collect_gone(&mut self) {
        for lists in [&mut self.watches, &mut self.pairs] {
            for w in lists {
                w.clear();
            }
        }
        let old = std::mem::take(&mut self.arena);
        self.arena.reserve(old.len());
        let (given, learnts) = (
            std::mem::take(&mut self.given),
            std::mem::take(&mut self.learnts),
        );
        for (list, learnt) in [(given, false), (learnts, true)] {
            for at in list {
                let i = at as usize;
                let (len, meta) = (old[i] as usize, old[i + 1]);
                if meta & GONE != 0 {
                    continue;
                }
                let to = self.arena.len() as u32;
                self.arena.push(len as u32);
                self.arena.push(meta & !(1 << 31));
                self.arena.extend_from_slice(&old[i + HEAD..i + HEAD + len]);
                if learnt {
                    self.learnts.push(to);
                } else {
                    self.given.push(to);
                }
                self.watch(to);
            }
        }
        self.indexed = false;
    }

    /// At level 0, what a sum forces is a fact no analysis will come back to: log why now.
    fn justify<const STRICT: bool>(&mut self, reason: u32, implied: Lit) -> Result<(), Halt> {
        if self.log.is_some() && self.lim.is_empty() {
            let clauses = self.arena.len();
            if let Err(halt) = self.because::<STRICT>(reason, implied) {
                if matches!(halt, Halt::Steps) {
                    return Err(halt);
                }
                // A proof with a hole is no proof.
                if let Some(log) = &mut self.log {
                    log.literals = u64::MAX / 2;
                }
            }
            self.arena.truncate(clauses);
        }
        Ok(())
    }

    /// The clauses sums, parities and rules have given so far, with the proof log on: the
    /// lemmas of a refutation follow from the clauses and these. Check each against what it
    /// comes from ([`sum_implies`], [`xor_implies`], [`crate::reach::Reach::implies`]),
    /// then replay with them as given.
    pub fn axioms(&self) -> &[(Source, Vec<i32>)] {
        self.log.as_ref().map_or(&[], |log| &log.axioms)
    }

    fn axiom(&mut self, source: Source, clause: Vec<i32>) {
        if let Some(log) = &mut self.log {
            log.literals += clause.len() as u64 + 1;
            if log.literals <= log.cap {
                log.axioms.push((source, clause));
            }
        }
    }

    /// What a sum forces as it stands. The sum itself when it is passed, else `NONE`.
    fn weigh<const STRICT: bool>(&mut self, at: u32) -> Result<u32, Halt> {
        let linear = &self.linears[at as usize];
        let (guard, slack) = (linear.guard, linear.bound - linear.sum);
        let active = guard == 0 || self.val[guard as usize] > 0;
        if slack < 0 {
            if active {
                return Ok(at | SUM);
            }
            if self.val[guard as usize] == 0 {
                self.m.propagations += 1;
                self.enqueue(guard ^ 1, at | SUM);
                self.justify::<STRICT>(at | SUM, guard ^ 1)?;
            }
            return Ok(NONE);
        }
        if !active {
            return Ok(NONE);
        }
        for i in 0..self.linears[at as usize].parts.len() {
            let part = &self.linears[at as usize].parts[i];
            if part.weight * i64::from(part.span) <= slack {
                break;
            }
            self.m.charge::<STRICT>(self.budget.steps, 1)?;
            let k = i64::from(part.held) + slack / part.weight;
            if k < i64::from(part.span) {
                let l = part.nth(k as u32);
                if self.val[l as usize] == 0 {
                    self.m.propagations += 1;
                    self.enqueue(l ^ 1, at | SUM);
                    self.justify::<STRICT>(at | SUM, l ^ 1)?;
                }
            }
        }
        Ok(NONE)
    }

    /// Count one more literal of the trail in the sums and parities that hold it, then
    /// let each say what it forces. Counting first: whatever conflict comes back, the
    /// count is whole, and taking the trail back undoes exactly what was counted.
    fn tally<const STRICT: bool>(&mut self) -> Result<u32, Halt> {
        let p = self.trail[self.tallied] as usize;
        self.tallied += 1;
        let uses = std::mem::take(&mut self.uses[p]);
        let xor_uses = std::mem::take(&mut self.xor_uses[p]);
        self.m
            .charge::<STRICT>(self.budget.steps, (uses.len() + xor_uses.len()) as u64)?;
        for &(at, part) in &uses {
            if part != NONE {
                let linear = &mut self.linears[at as usize];
                let part = &mut linear.parts[part as usize];
                part.held += 1;
                linear.sum += part.weight;
            }
        }
        for &(at, named) in &xor_uses {
            let xor = &mut self.xors[at as usize];
            xor.held += 1;
            if named {
                xor.parity = !xor.parity;
            }
        }
        let mut conflict = NONE;
        for &(at, _) in &uses {
            conflict = self.weigh::<STRICT>(at)?;
            if conflict != NONE {
                break;
            }
        }
        if conflict == NONE {
            for &(at, _) in &xor_uses {
                conflict = self.weigh_xor::<STRICT>(at)?;
                if conflict != NONE {
                    break;
                }
            }
        }
        self.uses[p] = uses;
        self.xor_uses[p] = xor_uses;
        Ok(conflict)
    }

    /// What a parity forces as it stands: itself when every literal has a value and the
    /// parity is wrong, else `NONE`, forcing the last open literal when one is left.
    fn weigh_xor<const STRICT: bool>(&mut self, at: u32) -> Result<u32, Halt> {
        let xor = &self.xors[at as usize];
        if xor.held == xor.lits.len() {
            return Ok(if xor.parity != xor.rhs {
                at | XOR
            } else {
                NONE
            });
        }
        if xor.held + 1 == xor.lits.len() {
            self.m
                .charge::<STRICT>(self.budget.steps, xor.lits.len() as u64)?;
            // The one literal still open, if it is: a value the trail holds but the count
            // has not reached is judged when the count reaches it.
            if let Some(&l) = xor.lits.iter().find(|&&l| self.val[l as usize] == 0) {
                let forced = if xor.parity != xor.rhs { l } else { l ^ 1 };
                self.m.propagations += 1;
                self.enqueue(forced, at | XOR);
                self.justify::<STRICT>(at | XOR, forced)?;
            }
        }
        Ok(NONE)
    }

    /// Where the literals of a reason stand in the arena. Those of a sum are written there,
    /// past the clauses: the caller takes them back. `implied` is what the reason forced, 0
    /// for a conflict.
    fn because<const STRICT: bool>(
        &mut self,
        reason: u32,
        implied: Lit,
    ) -> Result<(usize, usize), Halt> {
        if reason & XOR != 0 {
            // The clause the parity stands for here: what it forced, and the opposite of
            // every value it was forced from. One of the clauses that spell the parity
            // out, when there are few enough to spell.
            let from = self.arena.len();
            let xor = &self.xors[(reason ^ XOR) as usize];
            self.m
                .charge::<STRICT>(self.budget.steps, xor.lits.len() as u64)?;
            if implied != 0 {
                self.arena.push(implied);
            }
            for &l in &xor.lits {
                if of(l) != of(implied) {
                    self.arena
                        .push(if self.val[l as usize] > 0 { l ^ 1 } else { l });
                }
            }
            if self.log.is_some() {
                let source = Source::Xor(xor.source);
                let clause = self.arena[from..].iter().map(|&l| outer(l)).collect();
                self.axiom(source, clause);
            }
            return Ok((from, self.arena.len()));
        }
        if reason & SUM == 0 {
            let at = reason as usize;
            if at >= self.arena.len() {
                return Err(Error::InternalInvariant.into());
            }
            return Ok((at + HEAD, at + HEAD + self.arena[at] as usize));
        }
        let from = self.arena.len();
        let linear = &self.linears[(reason ^ SUM) as usize];
        let before = if implied == 0 {
            self.tallied
        } else {
            self.place[of(implied)] as usize
        };
        let known = |l: Lit| self.val[l as usize] > 0 && (self.place[of(l)] as usize) < before;
        if implied != 0 {
            self.m.charge::<STRICT>(self.budget.steps, 1)?;
            self.arena.push(implied);
        }
        if linear.guard != 0 && implied != linear.guard ^ 1 {
            self.m.charge::<STRICT>(self.budget.steps, 1)?;
            self.arena.push(linear.guard ^ 1);
        }
        // What each part surely adds: the implied one, as if it had held after all.
        let mut sum = 0;
        let mut why: Vec<(usize, u32)> = vec![];
        for thorough in [false, true] {
            sum = 0;
            why.clear();
            for (i, part) in linear.parts.iter().enumerate() {
                let mut held = part.rank(implied ^ 1).map_or(0, |k| k + 1);
                if held == 0 || implied == 0 {
                    // The last of its literals known to hold: it says the most.
                    let mut top = part.span;
                    if part.span > 1 && !thorough {
                        // They hold in order, but in the middle of a propagation.
                        let (mut low, mut high) = (0, part.span);
                        while low < high {
                            let mid = (low + high) / 2;
                            if self.val[part.nth(mid) as usize] > 0 {
                                low = mid + 1;
                            } else {
                                high = mid;
                            }
                        }
                        top = low;
                    }
                    held = (0..top)
                        .rev()
                        .find(|&k| known(part.nth(k)))
                        .map_or(0, |k| k + 1);
                    if held > 0 {
                        why.push((i, held));
                    }
                }
                sum += part.weight * i64::from(held);
            }
            if sum > linear.bound {
                break;
            }
        }
        // More than needed is known: say only what is enough, leaving out late news first.
        let mut spare = sum - linear.bound - 1;
        if spare < 0 {
            return Err(Error::InternalInvariant.into());
        }
        if spare > 0 {
            why.sort_by_key(|&(i, held)| {
                std::cmp::Reverse(self.place[of(linear.parts[i].nth(held - 1))])
            });
        }
        for (i, mut held) in why {
            let part = &linear.parts[i];
            let less = (spare / part.weight).min(i64::from(held)) as u32;
            if less == held {
                spare -= part.weight * i64::from(held);
                continue;
            }
            if less > 0 && known(part.nth(held - less - 1)) {
                spare -= part.weight * i64::from(less);
                held -= less;
            }
            self.m.charge::<STRICT>(self.budget.steps, 1)?;
            self.arena.push(part.nth(held - 1) ^ 1);
        }
        if self.log.is_some() {
            let source = Source::Sum(linear.source);
            let clause = self.arena[from..].iter().map(|&l| outer(l)).collect();
            self.axiom(source, clause);
        }
        Ok((from, self.arena.len()))
    }

    fn spent(&self) -> bool {
        self.m.steps >= self.budget.steps || self.m.propagations >= self.budget.propagations
    }

    fn propagate<const STRICT: bool>(&mut self) -> Result<Flow, Halt> {
        while self.qhead < self.trail.len() {
            if self.spent() {
                return Ok(Flow::Spent);
            }
            let p = self.trail[self.qhead];
            self.qhead += 1;
            if self.tallied < self.qhead {
                let conflict = self.tally::<STRICT>()?;
                if conflict != NONE {
                    self.qhead = self.trail.len();
                    return Ok(Flow::Conflict(conflict));
                }
            }
            let pairs = std::mem::take(&mut self.pairs[p as usize]);
            let mut conflict = NONE;
            self.m
                .charge::<STRICT>(self.budget.steps, 1 + pairs.len() as u64)?;
            for w in &pairs {
                match self.value(w.blocker) {
                    0 => {
                        self.m.propagations += 1;
                        self.enqueue(w.blocker, w.clause);
                    }
                    1 => {}
                    _ => {
                        conflict = w.clause;
                        break;
                    }
                }
            }
            self.pairs[p as usize] = pairs;
            if conflict != NONE {
                self.qhead = self.trail.len();
                return Ok(Flow::Conflict(conflict));
            }
            let gone = p ^ 1;
            let mut ws = std::mem::take(&mut self.watches[p as usize]);
            let (mut i, mut j) = (0, 0);
            self.m
                .charge::<STRICT>(self.budget.steps, ws.len() as u64)?;
            while i < ws.len() {
                let w = ws[i];
                i += 1;
                if self.val[w.blocker as usize] > 0 {
                    ws[j] = w;
                    j += 1;
                    continue;
                }
                let at = w.clause as usize;
                let len = self.arena[at] as usize;
                let lits = &mut self.arena[at + HEAD..at + HEAD + len];
                let first = lits[0] ^ lits[1] ^ gone;
                if first != w.blocker && self.val[first as usize] > 0 {
                    ws[j] = Watch {
                        clause: w.clause,
                        blocker: first,
                    };
                    j += 1;
                    continue;
                }
                // Do not scan an arbitrarily long clause on the last step. A
                // truncated scan without a match fails the full charge below.
                let scan = if STRICT {
                    (self.budget.steps - self.m.steps)
                        .saturating_add(1)
                        .min(len as u64)
                        .max(2) as usize
                } else {
                    len
                };
                let other = lits[2..scan]
                    .iter()
                    .position(|&l| self.val[l as usize] >= 0);
                self.m
                    .charge::<STRICT>(self.budget.steps, other.map_or(len, |k| k + 2) as u64)?;
                if let Some(k) = other {
                    let next = lits[k + 2];
                    if self.val[next as usize] > 0 {
                        // Already satisfied: remember by what, and leave the watches alone.
                        ws[j] = Watch {
                            clause: w.clause,
                            blocker: next,
                        };
                        j += 1;
                        continue;
                    }
                    lits[0] = first;
                    lits[1] = next;
                    lits[k + 2] = gone;
                    self.watches[next as usize ^ 1].push(Watch {
                        clause: w.clause,
                        blocker: first,
                    });
                    continue;
                }
                ws[j] = Watch {
                    clause: w.clause,
                    blocker: first,
                };
                j += 1;
                if self.val[first as usize] < 0 {
                    conflict = w.clause;
                    self.qhead = self.trail.len();
                    ws.copy_within(i.., j);
                    j += ws.len() - i;
                    break;
                }
                self.m.propagations += 1;
                self.enqueue(first, w.clause);
            }
            ws.truncate(j);
            self.watches[p as usize] = ws;
            if conflict != NONE {
                return Ok(Flow::Conflict(conflict));
            }
        }
        Ok(Flow::Quiet)
    }

    fn cancel(&mut self, level: usize) {
        if self.lim.len() <= level {
            return;
        }
        let at = self.lim[level];
        self.untally(at);
        for k in (at..self.trail.len()).rev() {
            let l = self.trail[k];
            let v = of(l);
            self.val[l as usize] = 0;
            self.val[l as usize ^ 1] = 0;
            self.reason[v] = NONE;
            self.phase[v] = l & 1 == 0;
            if self.pos[v] == NONE {
                self.heap_insert(v as u32);
            }
        }
        self.trail.truncate(at);
        self.lim.truncate(level);
        self.qhead = at;
    }

    fn untally(&mut self, at: usize) {
        while self.tallied > at {
            self.tallied -= 1;
            let p = self.trail[self.tallied] as usize;
            for &(at, part) in &self.uses[p] {
                if part != NONE {
                    let linear = &mut self.linears[at as usize];
                    let part = &mut linear.parts[part as usize];
                    part.held -= 1;
                    linear.sum -= part.weight;
                }
            }
            for &(at, named) in &self.xor_uses[p] {
                let xor = &mut self.xors[at as usize];
                xor.held -= 1;
                if named {
                    xor.parity = !xor.parity;
                }
            }
        }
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

    /// Put the heap back in order after activities were changed in bulk.
    fn heapify(&mut self) {
        for i in (0..self.heap.len() / 2).rev() {
            self.sift_down(i);
        }
        self.stale = false;
    }

    // ---- decisions read from the formula as it stands ----

    /// What each literal weighs on the given clauses still open.
    fn weights(&mut self) -> Vec<u64> {
        let mut weight = vec![0u64; self.val.len()];
        let mut steps = 0;
        for &at in &self.given {
            let lits = self.lits(at);
            steps += lits.len() as u64 + 1;
            if lits.iter().any(|&l| self.value(l) > 0) {
                continue;
            }
            let open = lits.iter().filter(|&&l| self.value(l) == 0).count();
            let each = if open == 2 { 5 } else { 1 };
            for &l in lits {
                if self.value(l) == 0 {
                    weight[l as usize] += each;
                }
            }
        }
        self.m.steps += steps;
        weight
    }

    fn index(&mut self) {
        self.occurrences.clear();
        self.occurrences.resize(self.val.len(), vec![]);
        for &at in &self.given {
            let len = self.arena[at as usize] as usize;
            self.m.steps += len as u64;
            for k in 0..len {
                let l = self.arena[at as usize + HEAD + k];
                self.occurrences[l as usize].push(at);
            }
        }
        self.indexed = true;
    }

    /// What the try on top of the trail is worth: the variables it has forced, and the given
    /// clauses it has shortened to two literals, weighed by the opposites of the two they keep.
    fn worth(&mut self, weight: &[u64]) -> u64 {
        let here = self.lim.len() as u32;
        let start = self.lim[self.lim.len() - 1];
        let (mut found, mut steps) = (0u64, 0);
        for k in start..self.trail.len() {
            if k > start {
                found = found.saturating_add(heft(weight, of(self.trail[k])));
            }
            let gone = self.trail[k] ^ 1;
            for &at in &self.occurrences[gone as usize] {
                let lits = self.lits(at);
                steps += lits.len() as u64 + 1;
                let (mut open, mut first, mut satisfied) = (0, 0, false);
                let mut kept = [0; 2];
                for &l in lits {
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
                        _ if first == 0 && self.level[of(l)] == here => first = l,
                        _ => {}
                    }
                }
                // Counted once: at the first of its literals this try made false.
                if !satisfied && open == 2 && first == gone {
                    let [a, b] = kept.map(|l| weight[l as usize ^ 1]);
                    found = found.saturating_add(a.saturating_mul(b));
                }
            }
        }
        self.m.steps += steps;
        found
    }

    /// Undo a try. Unlike `cancel`, the saved phases keep what the search itself left.
    fn retract(&mut self, level: usize) {
        let at = self.lim[level];
        self.untally(at);
        for k in at..self.trail.len() {
            let l = self.trail[k];
            self.val[l as usize] = 0;
            self.val[l as usize ^ 1] = 0;
            self.reason[of(l)] = NONE;
        }
        self.trail.truncate(at);
        self.lim.truncate(level);
        self.qhead = at;
    }

    /// The next decision of `Residual` (`width` 0) or `Lookahead`. A variable is open.
    fn choose(&mut self, width: usize) -> Result<Choice, Error> {
        let weight = self.weights();
        // Heaviest first, lowest variable on ties.
        let order = |v: &usize| (std::cmp::Reverse(heft(&weight, *v)), *v);
        let mut open: Vec<usize> = (1..self.level.len())
            .filter(|&v| self.val[2 * v] == 0)
            .collect();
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
                for (side, l) in [literal(v, true), literal(v, false)]
                    .into_iter()
                    .enumerate()
                {
                    self.m.tries += 1;
                    self.lim.push(self.trail.len());
                    self.enqueue(l, NONE);
                    match self.propagate::<false>().expect("incremental search") {
                        Flow::Spent => {
                            self.retract(base);
                            return Ok(Choice::Spent);
                        }
                        Flow::Conflict(c) => return Ok(Choice::Conflict(c)),
                        Flow::Quiet => {
                            cut[side] = self.worth(&weight);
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
        Ok(Choice::Literal(literal(best, self.phase[best])))
    }

    // ---- conflict analysis ----

    /// How many decision levels the literals span. `assumed` levels hold assumptions: they
    /// do not count.
    fn distance(&self, lits: &[Lit], assumed: u32) -> u32 {
        let mut spans: Vec<u32> = lits
            .iter()
            .map(|&l| self.level[of(l)].max(assumed))
            .collect();
        spans.sort_unstable();
        spans.dedup();
        spans.len() as u32
    }

    /// The clause a conflict teaches: its literal to assert first, then one of the level the
    /// search returns to, and that level. `self.bumped` holds the variables involved.
    fn analyze<const STRICT: bool>(
        &mut self,
        mut conflict: u32,
        assumed: u32,
    ) -> Result<(Vec<Lit>, usize, u32), Halt> {
        let here = self.lim.len() as u32;
        let mut learnt = vec![0];
        let mut open = 0usize;
        let mut pivot = 0;
        let mut at = self.trail.len();
        self.bumped.clear();
        let clauses = self.arena.len();
        loop {
            let (from, to) = self.because::<STRICT>(conflict, pivot)?;
            self.m
                .charge::<STRICT>(self.budget.steps, (to - from) as u64 + 1)?;
            let ci = conflict as usize;
            let meta = if conflict & (SUM | XOR) == 0 {
                self.arena[ci + 1]
            } else {
                0
            };
            if meta & LEARNT != 0 {
                // Its distance may have come down since it was learned.
                let mut lbd = meta >> LBD_SHIFT;
                if lbd > 2 {
                    lbd = lbd.min(self.distance(self.lits(conflict), assumed));
                }
                let used = if lbd <= 6 { 2 } else { 1 };
                self.arena[ci + 1] =
                    LEARNT | used << USED_SHIFT | lbd << LBD_SHIFT | (meta & VIVIFIED);
            }
            for k in from..to {
                let q = self.arena[k];
                let v = of(q);
                if q == pivot || self.seen[v] || self.level[v] == 0 {
                    continue;
                }
                self.seen[v] = true;
                self.bumped.push(v as u32);
                if self.level[v] >= here {
                    open += 1;
                } else {
                    learnt.push(q);
                }
            }
            loop {
                at = at.checked_sub(1).ok_or(Error::InternalInvariant)?;
                if self.seen[of(self.trail[at])] {
                    break;
                }
            }
            pivot = self.trail[at];
            self.seen[of(pivot)] = false;
            open = open.checked_sub(1).ok_or(Error::InternalInvariant)?;
            if open == 0 {
                break;
            }
            conflict = self.reason[of(pivot)];
        }
        learnt[0] = pivot ^ 1;
        // Drop the literals already implied by the others (recursive minimisation).
        let mut marked: Vec<Lit> = learnt[1..].to_vec();
        let mut out: Vec<Lit> = vec![];
        let levels = learnt[1..]
            .iter()
            .fold(0u32, |a, &l| a | 1 << (self.level[of(l)] & 31));
        let mut kept = vec![learnt[0]];
        for &l in &learnt[1..] {
            if self.reason[of(l)] == NONE
                || !self.redundant::<STRICT>(l, levels, &mut marked, &mut out)?
            {
                kept.push(l);
            }
        }
        self.arena.truncate(clauses);
        for l in marked {
            self.seen[of(l)] = false;
        }
        for l in out {
            self.kept_out[of(l)] = false;
        }
        // The second watch is a literal of the level the search returns to.
        let mut back = 0usize;
        if kept.len() > 1 {
            let k = (1..kept.len())
                .max_by_key(|&k| (self.level[of(kept[k])], std::cmp::Reverse(k)))
                .unwrap_or(1);
            kept.swap(1, k);
            back = self.level[of(kept[1])] as usize;
        }
        // Assumed literals go last: they stay false for the whole solve, so a search for
        // another literal to watch should meet the others first.
        if assumed > 0 && kept.len() > 2 {
            kept[2..].sort_by_key(|&l| self.level[of(l)] <= assumed);
        }
        let lbd = self.distance(&kept, assumed);
        Ok((kept, back, lbd))
    }

    /// True when `p` follows from literals already in the learned clause.
    fn redundant<const STRICT: bool>(
        &mut self,
        p: Lit,
        levels: u32,
        marked: &mut Vec<Lit>,
        out: &mut Vec<Lit>,
    ) -> Result<bool, Halt> {
        let top = marked.len();
        let mut stack = vec![p];
        while let Some(q) = stack.pop() {
            let (from, to) = self.because::<STRICT>(self.reason[of(q)], q ^ 1)?;
            self.m
                .charge::<STRICT>(self.budget.steps, (to - from) as u64)?;
            for k in from..to {
                let l = self.arena[k];
                let v = of(l);
                if v == of(q) || self.seen[v] || self.level[v] == 0 {
                    continue;
                }
                if self.reason[v] != NONE
                    && !self.kept_out[v]
                    && levels & (1 << (self.level[v] & 31)) != 0
                {
                    self.seen[v] = true;
                    stack.push(l);
                    marked.push(l);
                } else {
                    // Not implied; nor is anything this rests on.
                    for l in [l, q] {
                        if !self.kept_out[of(l)] && l != p {
                            self.kept_out[of(l)] = true;
                            out.push(l);
                        }
                    }
                    for &m in &marked[top..] {
                        self.seen[of(m)] = false;
                    }
                    marked.truncate(top);
                    return Ok(false);
                }
            }
        }
        Ok(true)
    }

    /// The assumptions that force `failed` to be false, `failed` included.
    fn failed_core(&mut self, failed: Lit) -> Result<Vec<i32>, Halt> {
        let mut core = vec![outer(failed)];
        if self.lim.is_empty() {
            return Ok(core);
        }
        let clauses = self.arena.len();
        self.seen[of(failed)] = true;
        for k in (self.lim[0]..self.trail.len()).rev() {
            let l = self.trail[k];
            let v = of(l);
            if !self.seen[v] {
                continue;
            }
            self.seen[v] = false;
            if self.reason[v] == NONE {
                core.push(outer(l));
            } else {
                let (from, to) = self.because::<false>(self.reason[v], l)?;
                self.m.steps += (to - from) as u64;
                for k in from..to {
                    let q = of(self.arena[k]);
                    if q != v && self.level[q] > 0 {
                        self.seen[q] = true;
                    }
                }
            }
        }
        self.arena.truncate(clauses);
        self.seen[of(failed)] = false;
        Ok(core)
    }

    // ---- learned clause database ----

    /// Forget the less useful learned clauses, take the facts known so far out of every
    /// clause, and close the gaps. At any level: clauses that are the reason of a value stay.
    fn reduce<const STRICT: bool>(&mut self) -> Result<(), Halt> {
        self.m.charge::<STRICT>(
            self.budget.steps,
            (self.given.len() + self.learnts.len()) as u64,
        )?;
        self.m.reductions += 1;
        self.reductions += 1;
        for k in 0..self.trail.len() {
            let v = of(self.trail[k]);
            if self.level[v] == 0 {
                self.reason[v] = NONE;
            } else if self.reason[v] & (SUM | XOR) == 0 {
                // Marked by a use that no round takes away here.
                self.arena[self.reason[v] as usize + 1] |= 1 << 31;
            }
        }
        let mut order: Vec<u32> = vec![];
        for &at in &self.learnts {
            let meta = &mut self.arena[at as usize + 1];
            let (lbd, used) = (
                (*meta & !(1 << 31) & !VIVIFIED) >> LBD_SHIFT,
                (*meta & USED) >> USED_SHIFT,
            );
            if used > 0 {
                *meta -= 1 << USED_SHIFT;
            }
            if lbd > 2 && used == 0 && *meta >> 31 == 0 {
                order.push(at);
            }
        }
        // Worst first: many decision levels, then long, then old.
        order.sort_by_key(|&at| {
            (
                std::cmp::Reverse((self.arena[at as usize + 1] & !VIVIFIED) >> LBD_SHIFT),
                std::cmp::Reverse(self.arena[at as usize]),
                at,
            )
        });
        for &at in order.iter().take(order.len() / 4 * 3) {
            self.arena[at as usize + 1] |= GONE;
        }
        self.collect::<STRICT>()
    }

    /// Drop the clauses marked `GONE` or satisfied by a fact, shorten the others by the
    /// facts, and rebuild the watches.
    fn collect<const STRICT: bool>(&mut self) -> Result<(), Halt> {
        let facts = self.lim.first().copied().unwrap_or(self.trail.len());
        let news = facts > self.cleaned;
        self.cleaned = facts;
        for lists in [&mut self.watches, &mut self.pairs] {
            for w in lists {
                w.clear();
            }
        }
        let old = std::mem::take(&mut self.arena);
        self.arena.reserve(old.len());
        let (given, learnts) = (
            std::mem::take(&mut self.given),
            std::mem::take(&mut self.learnts),
        );
        // Where each reason went.
        let mut moved: Vec<(u32, u32)> = vec![];
        for (list, learnt) in [(given, false), (learnts, true)] {
            for at in list {
                let i = at as usize;
                let (len, meta) = (old[i] as usize, old[i + 1]);
                let lits = &old[i + HEAD..i + HEAD + len];
                let fact = |l: Lit| self.level[of(l)] == 0;
                if meta & GONE != 0
                    || news && lits.iter().any(|&l| fact(l) && self.val[l as usize] > 0)
                {
                    continue;
                }
                self.m.charge::<STRICT>(self.budget.steps, len as u64)?;
                let to = self.arena.len() as u32;
                self.arena.push(len as u32);
                self.arena.push(meta & !(1 << 31));
                if news {
                    // A false watch means a satisfied clause: only the others are dropped.
                    let val = &self.val;
                    let level = &self.level;
                    self.arena.extend(
                        lits.iter()
                            .filter(|&&l| !(level[of(l)] == 0 && val[l as usize] < 0)),
                    );
                    self.arena[to as usize] = (self.arena.len() - to as usize - HEAD) as u32;
                } else {
                    self.arena.extend_from_slice(lits);
                }
                if meta >> 31 != 0 {
                    moved.push((at, to));
                }
                if learnt {
                    self.learnts.push(to);
                } else {
                    self.given.push(to);
                }
                self.watch(to);
            }
        }
        moved.sort_unstable();
        for k in facts..self.trail.len() {
            let v = of(self.trail[k]);
            if self.reason[v] & (SUM | XOR) == 0 {
                if let Ok(i) = moved.binary_search_by_key(&self.reason[v], |m| m.0) {
                    self.reason[v] = moved[i].1;
                }
            }
        }
        self.indexed = false;
        Ok(())
    }

    // ---- vivification ----

    /// The clause the negations of `lits` prove against the rest of the database, the
    /// clause itself unwatched by the caller: propagate the negations in turn. A conflict
    /// at one of them proves the clause up to it, and so does a literal the earlier
    /// negations already force; the test stops there, which is also the form reverse
    /// unit propagation replays. `None` when the budget ran out. The trail holds only
    /// facts on entry and on exit.
    fn vivify_clause(&mut self, lits: &[Lit]) -> Option<Vec<Lit>> {
        let mut kept: Vec<Lit> = vec![];
        for &l in lits {
            match self.value(l) {
                1 => {
                    kept.push(l);
                    break;
                }
                -1 => kept.push(l),
                _ => {
                    self.lim.push(self.trail.len());
                    self.enqueue(l ^ 1, NONE);
                    match self.propagate::<false>().expect("incremental search") {
                        Flow::Conflict(_) => {
                            kept.push(l);
                            break;
                        }
                        Flow::Spent => {
                            self.retract(0);
                            return None;
                        }
                        Flow::Quiet => kept.push(l),
                    }
                }
            }
        }
        self.retract(0);
        Some(kept)
    }

    /// One round of vivification at no decision: the learned clauses not yet vivified,
    /// oldest first, until the round has spent its share of steps. What a test shortens
    /// is replaced, and recorded like a learned clause. `Unknown` when the budget or the
    /// proof log ran out, `Refuted` when a test proved the empty clause; either way the
    /// solver stays usable.
    fn vivify_round(&mut self) -> Vivified {
        self.round_start = self.m.steps;
        self.round_tested = 0;
        self.round_shortened = 0;
        self.round_removed = 0;
        let done = self.vivify_round_inner();
        self.m.vivify_tested += self.round_tested;
        self.m.vivify_removed += self.round_removed;
        self.m.vivify_steps += self.m.steps - self.round_start;
        self.m.vivify_rounds += 1;
        done
    }

    fn vivify_round_inner(&mut self) -> Vivified {
        self.cancel(0);
        for k in 0..self.trail.len() {
            self.reason[of(self.trail[k])] = NONE;
        }
        if self.m.steps < self.vivify_mark {
            self.vivify_mark = 0;
        }
        let allowance = match self.vivify {
            Vivify::Adaptive => ((self.m.steps - self.vivify_mark) / self.vivify_share).max(2_000),
            _ => ((self.m.steps - self.vivify_mark) / VIVIFY_SHARE).max(20_000),
        };
        let until = self.m.steps + allowance;
        let mut changed = false;
        for at in self.learnts.clone() {
            if self.m.steps >= until {
                break;
            }
            let i = at as usize;
            let meta = self.arena[i + 1];
            if meta & (GONE | VIVIFIED) != 0 {
                continue;
            }
            self.m.steps += 1;
            let lits: Vec<Lit> = self
                .lits(at)
                .iter()
                .copied()
                .filter(|&l| self.value(l) == 0)
                .collect();
            self.arena[i + 1] |= VIVIFIED;
            // Down to what propagation already settled: the next collection takes it
            // out or shortens it. What the test proves, it proves against the rest of
            // the database, facts the clause was satisfied by or not.
            if lits.len() < 2 {
                continue;
            }
            self.round_tested += 1;
            // Out of the watches while it is tested: it must not prove itself.
            let watched = [self.arena[i + HEAD], self.arena[i + HEAD + 1]];
            for w in watched {
                let lists = if self.arena[i] == 2 {
                    &mut self.pairs
                } else {
                    &mut self.watches
                };
                let list = &mut lists[w as usize ^ 1];
                self.m.steps += list.len() as u64;
                list.retain(|watch| watch.clause != at);
            }
            let Some(shorter) = self.vivify_clause(&lits) else {
                self.watch(at);
                return Vivified::Unknown;
            };
            if shorter.len() >= lits.len() {
                self.watch(at);
                continue;
            }
            if !self.record(&shorter) {
                self.watch(at);
                return Vivified::Unknown;
            }
            self.arena[i + 1] |= GONE;
            self.m.vivified += 1;
            self.round_shortened += 1;
            self.round_removed += (lits.len() - shorter.len()) as u64;
            changed = true;
            match shorter.len() {
                0 => {
                    self.ok = false;
                    self.collect::<false>().expect("incremental search");
                    return Vivified::Refuted;
                }
                1 => {
                    // A fact: propagate it before anything else is tested against a
                    // trail that does not hold it yet.
                    self.enqueue(shorter[0], NONE);
                    match self.propagate::<false>().expect("incremental search") {
                        Flow::Conflict(_) => {
                            self.ok = false;
                            return Vivified::Refuted;
                        }
                        Flow::Spent => return Vivified::Unknown,
                        Flow::Quiet => {}
                    }
                    for k in 0..self.trail.len() {
                        self.reason[of(self.trail[k])] = NONE;
                    }
                    self.collect::<false>().expect("incremental search");
                    self.vivify_later();
                    return Vivified::Done;
                }
                _ => {
                    let to = self.attach(&shorter, Some((meta & !VIVIFIED) >> LBD_SHIFT));
                    self.arena[to as usize + 1] |= VIVIFIED;
                }
            }
        }
        if changed {
            self.collect::<false>().expect("incremental search");
        }
        self.vivify_later();
        Vivified::Done
    }

    /// Conflicts the adaptive schedule waits when rounds pay: longer on a larger
    /// formula, whose learned clauses are dearer to test and slower to go stale.
    fn vivify_base_wait(&self) -> u64 {
        VIVIFY_UNIT * (1 + (self.given.len() / 32_768) as u64)
    }

    /// The next round waits longer than this one did, and its share counts from here.
    /// Adaptive: what the round just proved sets both. The yield is literals removed
    /// per thousand steps spent. A round that removes at least one per thousand steps
    /// pays: larger share, base wait. One that removes under one per four thousand
    /// does not: twice the wait, half the share. Between the two the wait grows by
    /// the base, as the fixed schedule's does, and the share holds. A round with
    /// nothing to test only waits longer. On the circuit bench the rounds remove
    /// about half a literal per thousand steps, so the schedule throttles itself
    /// there instead of spending the fixed schedule's share throughout.
    fn vivify_later(&mut self) {
        self.vivify_rounds += 1;
        match self.vivify {
            Vivify::Adaptive => {
                let spent = (self.m.steps - self.round_start).max(1);
                if self.round_tested == 0 {
                    self.vivify_wait = (self.vivify_wait * 2).min(VIVIFY_MAX_WAIT);
                } else if self.round_removed * 1_000 >= spent {
                    self.vivify_share = (self.vivify_share / 2).max(VIVIFY_SHARE);
                    self.vivify_wait = self.vivify_base_wait();
                } else if self.round_removed * 4_000 < spent {
                    self.vivify_share = (self.vivify_share * 2).min(VIVIFY_MAX_SHARE);
                    self.vivify_wait = (self.vivify_wait * 2).min(VIVIFY_MAX_WAIT);
                } else {
                    self.vivify_wait =
                        (self.vivify_wait + self.vivify_base_wait()).min(VIVIFY_MAX_WAIT);
                }
                self.vivify_at = self.conflicts + self.vivify_wait;
            }
            _ => {
                self.vivify_at = self.conflicts + VIVIFY_UNIT * (self.vivify_rounds + 1);
            }
        }
        self.vivify_mark = self.m.steps;
    }

    // ---- probing ----

    /// One try: propagate `l` on top of the facts. What it forces, `l` included;
    /// `None` on a conflict, which proves `l` a failed literal. The trail holds
    /// only facts on entry and on exit. `Err` when the budget ran out.
    fn probe_try(&mut self, l: Lit) -> Result<Option<Vec<Lit>>, ()> {
        self.lim.push(self.trail.len());
        self.enqueue(l, NONE);
        let forced = match self.propagate() {
            Ok(Flow::Conflict(_)) => None,
            Ok(Flow::Spent) => {
                self.retract(0);
                return Err(());
            }
            Ok(Flow::Quiet) => Some(self.trail[self.lim[0]..].to_vec()),
            Err(_) => {
                self.retract(0);
                return Err(());
            }
        };
        self.retract(0);
        Ok(forced)
    }

    /// One round of probing at no decision: the most active open variables not
    /// probed in the round before, each tried both ways, until the round has spent
    /// its share of steps. The share is checked between variables, so one variable
    /// can spend past it; the budget itself is checked inside propagation, as
    /// everywhere. Facts are recorded like learned units, then propagated.
    /// `Unknown` when the budget or the proof log ran out, `Refuted` when the facts
    /// contradict the clauses; either way the solver stays usable.
    fn probe_round(&mut self) -> Vivified {
        let start = self.m.steps;
        let done = self.probe_round_inner();
        self.m.probe_steps += self.m.steps - start;
        self.m.probe_rounds += 1;
        done
    }

    fn probe_round_inner(&mut self) -> Vivified {
        self.cancel(0);
        if self.m.steps < self.probe_mark {
            self.probe_mark = 0;
        }
        let allowance = ((self.m.steps - self.probe_mark) / self.probe_share).max(20_000);
        let until = self.m.steps + allowance;
        let mut candidates: Vec<usize> = (1..self.level.len())
            .filter(|&v| {
                self.val[2 * v] == 0
                    && (self.probe_rounds == 0 || self.probed_in[v] < self.probe_rounds)
            })
            .collect();
        self.m.steps += 2 * candidates.len() as u64;
        candidates.sort_by(|&a, &b| {
            self.activity[b]
                .partial_cmp(&self.activity[a])
                .unwrap_or(std::cmp::Ordering::Equal)
                .then(a.cmp(&b))
        });
        candidates.truncate(PROBE_CANDIDATES);
        let mut facts: Vec<Lit> = vec![];
        for v in candidates {
            if self.m.steps >= until {
                break;
            }
            if self.val[2 * v] != 0 {
                continue;
            }
            self.probed_in[v] = self.probe_rounds + 1;
            self.m.probed += 1;
            let pos = literal(v, true);
            let (a, b) = match (self.probe_try(pos), self.probe_try(pos ^ 1)) {
                (Ok(a), Ok(b)) => (a, b),
                _ => return Vivified::Unknown,
            };
            match (a, b) {
                (None, None) => {
                    // Both ways fail: the clauses alone are contradictory.
                    if !self.record(&[pos]) || !self.record(&[pos ^ 1]) {
                        return Vivified::Unknown;
                    }
                    self.ok = false;
                    return Vivified::Refuted;
                }
                (None, Some(_)) => facts.push(pos ^ 1),
                (Some(_), None) => facts.push(pos),
                (Some(forced), Some(other)) => {
                    self.probe_stamps += 1;
                    let stamp = self.probe_stamps;
                    for &l in &forced {
                        self.probe_stamp[l as usize] = stamp;
                    }
                    self.m.steps += forced.len() as u64 + other.len() as u64;
                    facts.extend(
                        other
                            .into_iter()
                            .filter(|&l| self.probe_stamp[l as usize] == stamp),
                    );
                }
            }
        }
        facts.sort_unstable();
        facts.dedup();
        facts.retain(|&l| self.value(l) == 0);
        if facts.iter().any(|&l| facts.binary_search(&(l ^ 1)).is_ok()) {
            self.ok = false;
            return Vivified::Refuted;
        }
        let found = facts.len() as u64;
        for &l in &facts {
            if !self.record(&[l]) {
                return Vivified::Unknown;
            }
        }
        self.m.probe_facts += found;
        for &l in &facts {
            self.enqueue(l, NONE);
        }
        let outcome = match self.propagate() {
            Ok(Flow::Conflict(_)) => {
                self.ok = false;
                Vivified::Refuted
            }
            Ok(Flow::Spent) => Vivified::Unknown,
            Ok(Flow::Quiet) => Vivified::Done,
            Err(_) => Vivified::Unknown,
        };
        // A round that proved facts earns a larger share and the base wait; one
        // that proved none waits longer for less, like vivification.
        if found > 0 {
            self.probe_share = (self.probe_share / 2).max(PROBE_MIN_SHARE);
            self.probe_wait = 2 * self.vivify_base_wait();
        } else {
            self.probe_share = (self.probe_share * 2).min(PROBE_MAX_SHARE);
            self.probe_wait = (self.probe_wait * 2).min(PROBE_MAX_WAIT);
        }
        self.probe_rounds += 1;
        self.probe_at = self.conflicts + self.probe_wait;
        self.probe_mark = self.m.steps;
        outcome
    }

    fn record(&mut self, lemma: &[Lit]) -> bool {
        match &mut self.log {
            None => true,
            Some(log) => {
                log.literals += lemma.len() as u64 + 1;
                if log.literals > log.cap {
                    return false;
                }
                log.lemmas.push(lemma.iter().map(|&l| outer(l)).collect());
                true
            }
        }
    }

    fn refuted(&mut self, core: Vec<i32>) -> Witness {
        let last: Vec<Lit> = core.iter().map(|&l| inner(-l)).collect();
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
        self.solve_with(&mut [], assumptions, budget)
    }

    /// [`Solver::solve`] taken up again after a limit ended it. A new `solve` forgets the
    /// longest trail the search reached without a conflict, which its decisions aim at; this
    /// one keeps it, as the search would have had it gone on. For one search cut into several
    /// calls: on Latin squares of order 35 the pieces of a search that forgot it took 1.8
    /// times the steps of the whole. Every call still starts from no decision, so pieces of
    /// one length may never end: give each more than the one before.
    pub fn resume(&mut self, assumptions: &[i32], budget: Budget) -> Result<Attempt, Error> {
        self.search_from::<false>(&mut [], assumptions, budget, false)
    }

    /// [`Solver::solve`] under rules as well: a model obeys them, and a refutation may rest
    /// on them. The clauses they gave stay, so a later solve without them is not a solve of
    /// the clauses alone.
    pub fn solve_with(
        &mut self,
        rules: &mut [&mut dyn Rule],
        assumptions: &[i32],
        budget: Budget,
    ) -> Result<Attempt, Error> {
        self.search_from::<false>(rules, assumptions, budget, true)
    }

    /// Descent uses activity search without rules or assumptions. A strict stop
    /// can leave a partially scanned watch list or moved arena. Drop that state
    /// on interruption, keeping the solver in place between successful attempts.
    pub(crate) fn solve_for_descent(
        slot: &mut Option<Self>,
        budget: Budget,
    ) -> Result<Attempt, Error> {
        let s = slot.as_mut().ok_or(Error::InternalInvariant)?;
        if s.branching != Branching::Activity {
            return Err(Error::InvalidInput);
        }
        let a = s.search_from::<true>(&mut [], &[], budget, true)?;
        if matches!(a.witness, Witness::Unknown) {
            *slot = None;
        }
        Ok(a)
    }

    fn search_from<const STRICT: bool>(
        &mut self,
        rules: &mut [&mut dyn Rule],
        assumptions: &[i32],
        budget: Budget,
        anew: bool,
    ) -> Result<Attempt, Error> {
        for &l in assumptions {
            self.admit(l)?;
        }
        if !STRICT && self.detect_pending {
            self.detect_xors();
        }
        self.m = Metrics::default();
        self.budget = budget;
        if self.stale {
            self.heapify();
        }
        if anew {
            self.target_size = 0;
        }
        let assumptions: Vec<Lit> = assumptions.iter().map(|&l| inner(l)).collect();
        // The assumptions the last solve established and this one shares, in order, stay
        // on the trail with all they imply: a hundred thousand of them are not decided and
        // propagated again for a solve that differs from the last by one literal. A level
        // stands for the assumption of its rank, so a record longer than the levels left
        // costs nothing: what is not on the trail is decided as usual.
        let shared = self
            .kept
            .iter()
            .zip(&assumptions)
            .take_while(|(kept, next)| kept == next)
            .count();
        self.cancel(shared);
        self.searching = true;
        let found = match self.search::<STRICT>(&assumptions, rules) {
            Ok(w) => Ok(w),
            Err(Halt::Failed(e)) => Err(e),
            Err(Halt::Steps) => {
                // Only the discardable solver can interrupt a unit of work.
                debug_assert!(STRICT);
                return Ok(Attempt {
                    witness: Witness::Unknown,
                    metrics: self.m,
                });
            }
        };
        self.searching = false;
        match found {
            // A model and a refutation leave a trail closed under propagation at every
            // level: the assumption levels are kept, when that was asked for.
            Ok(Witness::Model(_) | Witness::Refuted { .. }) if self.keeping => {
                self.cancel(assumptions.len());
                self.kept = assumptions;
            }
            // A search cut short may have met a conflict it did not record, and one that
            // failed stopped anywhere: nothing of their trail is kept.
            _ => self.forget_trail(),
        }
        let witness = found?;
        Ok(Attempt {
            witness,
            metrics: self.m,
        })
    }

    /// Keep, from one solve to the next, the levels of the assumptions the two begin with,
    /// in order, and all they imply: a solve that differs from the last by its final
    /// assumptions decides and propagates only those. For a caller that asks the same
    /// question many times over, a few assumptions apart.
    ///
    /// Off unless asked for: a solve then leaves the trail at the facts, which is what an
    /// operation between two solves starts from. The ones that add or change a constraint
    /// ([`Self::add_clause`], [`Self::add_linear`], [`Self::tighten`], [`Self::add_xor`],
    /// [`Self::detect_xors`]) let go of what was kept; one written later must do the same.
    pub fn keep_assumptions(&mut self, keep: bool) {
        self.keeping = keep;
        if !keep {
            self.forget_trail();
        }
    }

    /// A clause stored as it comes, without letting go of the trail: what an operation
    /// written without [`Self::forget_trail`] would do, for the tests.
    #[cfg(test)]
    pub(crate) fn store_over_the_trail(&mut self, clause: &[i32]) {
        let c: Vec<Lit> = clause.iter().map(|&l| inner(l)).collect();
        self.attach(&c, None);
    }

    /// Back to the facts: the trail a solve left for the next is let go.
    fn forget_trail(&mut self) {
        self.cancel(0);
        self.kept.clear();
    }

    /// Remember the values of the longest trail seen without a conflict.
    fn remember<const STRICT: bool>(&mut self, quiet: usize) -> Result<(), Halt> {
        if quiet > self.target_size {
            self.m
                .charge::<STRICT>(self.budget.steps, quiet as u64 / 8)?;
            self.target_size = quiet;
            self.target.fill(0);
            for &l in &self.trail[..quiet] {
                self.target[of(l)] = if l & 1 == 0 { 1 } else { -1 };
            }
        }
        Ok(())
    }

    fn bump<const STRICT: bool>(&mut self) -> Result<(), Halt> {
        let bumped = std::mem::take(&mut self.bumped);
        self.m
            .charge::<STRICT>(self.budget.steps, bumped.len() as u64)?;
        for &v in &bumped {
            self.bump_by(v as usize, self.inc);
        }
        self.inc /= 0.95;
        self.bumped = bumped;
        Ok(())
    }

    /// The most active open variable, taken out of the heap.
    fn next_open<const STRICT: bool>(&mut self) -> Result<Option<usize>, Halt> {
        while let Some(v) = self.heap_pop() {
            let v = v as usize;
            if self.val[2 * v] == 0 {
                return Ok(Some(v));
            }
            self.m.charge::<STRICT>(self.budget.steps, 1)?;
        }
        Ok(None)
    }

    /// The level a restart may keep: decisions it would take again in the same order.
    fn reusable<const STRICT: bool>(&mut self, assumed: usize) -> Result<usize, Halt> {
        let Some(next) = self.next_open::<STRICT>()? else {
            return Ok(assumed);
        };
        self.heap_insert(next as u32);
        Ok((assumed..self.lim.len())
            .find(|&level| !self.before(of(self.trail[self.lim[level]]) as u32, next as u32))
            .unwrap_or(self.lim.len()))
    }

    /// Ask the rules what the values so far break. The clause to learn from, `NONE` when all
    /// is well, or nothing when the clauses only add values to propagate.
    fn consult(&mut self, rules: &mut [&mut dyn Rule]) -> Result<Option<u32>, Error> {
        let mut broken = vec![];
        let values = Values {
            val: &self.val,
            steps: std::cell::Cell::new(0),
        };
        let mut from = vec![];
        for (i, rule) in rules.iter_mut().enumerate() {
            rule.check(&values, &mut broken);
            from.resize(broken.len(), Source::Rule(i));
        }
        self.m.steps += values.steps.get();
        if broken.is_empty() {
            let values = Values {
                val: &self.val,
                steps: std::cell::Cell::new(0),
            };
            let mut ideas = vec![];
            for rule in rules.iter_mut() {
                ideas.extend(rule.suggest(&values));
            }
            self.m.steps += values.steps.get();
            for &l in &ideas {
                self.admit(l)?;
            }
            self.ideas = ideas.iter().map(|&l| inner(l)).collect();
            self.idea = 0;
            return Ok(Some(NONE));
        }
        // All are stored; the one broken at the lowest level is the one to go back for.
        let mut lowest: Option<(u32, Vec<Lit>)> = None;
        let mut stored = vec![];
        for (clause, source) in broken.into_iter().zip(from) {
            for &l in &clause {
                self.admit(l)?;
            }
            let mut c: Vec<Lit> = clause.iter().map(|&l| inner(l)).collect();
            c.sort_unstable();
            c.dedup();
            // The last to be false first, an open one before all.
            c.sort_by_key(|&l| match self.value(l) {
                0 => (0, 0),
                _ => (1, u32::MAX - self.level[of(l)]),
            });
            if c.iter().any(|&l| self.value(l) > 0) || c.get(1).is_some_and(|&l| self.value(l) == 0)
            {
                return Err(Error::InternalInvariant);
            }
            self.m.steps += c.len() as u64;
            self.axiom(source, clause);
            // Where it says something: all false, at its highest level; one open, at the
            // highest of the others; a single literal is a fact.
            let open = c.len() == 1 || c.first().is_some_and(|&l| self.value(l) == 0);
            let level = c.get(usize::from(open)).map_or(0, |&l| self.level[of(l)]);
            if lowest.as_ref().is_none_or(|(best, _)| level < *best) {
                lowest = Some((level, c.clone()));
            }
            stored.push(c);
        }
        let (level, first) = lowest.ok_or(Error::InternalInvariant)?;
        self.indexed = false;
        self.cancel(level as usize);
        let mut at = NONE;
        for c in stored {
            // One literal says a fact: it is taken in below, at level 0.
            if c.len() > 1 {
                let i = self.attach(&c, None);
                if c == first {
                    at = i;
                } else if self.value(c[0]) == 0 && self.value(c[1]) < 0 {
                    // The others are false too: they were before the second.
                    self.enqueue(c[0], i);
                }
            }
        }
        match first.len() {
            0 => self.ok = false,
            1 if self.value(first[0]) < 0 => self.ok = false,
            1 => self.enqueue(first[0], NONE),
            _ if self.value(first[0]) == 0 => self.enqueue(first[0], at),
            _ => return Ok(Some(at)),
        }
        Ok(None)
    }

    fn search<const STRICT: bool>(
        &mut self,
        assumptions: &[Lit],
        rules: &mut [&mut dyn Rule],
    ) -> Result<Witness, Halt> {
        if !self.ok {
            return Ok(self.refuted(vec![]));
        }
        let assumed = assumptions.len();
        let active = self.branching == Branching::Activity;
        let (mut round, mut since) = (0u64, 0u64);
        let mut ask_at = 0;
        let mut asked = false;
        // The conflict of a try the lookahead kept as a decision, for the next turn.
        let mut met = None;
        loop {
            let flow = match met.take() {
                Some(c) => Flow::Conflict(c),
                None => self.propagate::<STRICT>()?,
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
                    self.conflicts += 1;
                    if self.lim.is_empty() {
                        if c & (SUM | XOR) != 0 {
                            self.justify::<STRICT>(c, 0)?;
                        }
                        self.ok = false;
                        return Ok(self.refuted(vec![]));
                    }
                    since += 1;
                    self.idea = 0;
                    if active {
                        self.remember::<STRICT>(self.lim[self.lim.len() - 1])?;
                    }
                    let (learnt, back, lbd) = self.analyze::<STRICT>(c, assumed as u32)?;
                    self.bump::<STRICT>()?;
                    self.cancel(back);
                    if !self.record(&learnt) {
                        return Ok(Witness::Unknown);
                    }
                    let reason = if learnt.len() == 1 {
                        NONE
                    } else {
                        self.attach(&learnt, Some(lbd))
                    };
                    self.enqueue(learnt[0], reason);
                }
                Flow::Quiet => {
                    // Inprocessing rounds charge their own shares outside the
                    // strict step accounting, so a descent never runs them.
                    if !STRICT && self.vivify == Vivify::Adaptive && self.vivify_rounds == 0 {
                        self.vivify_at = self.vivify_at.max(self.vivify_base_wait());
                    }
                    if !STRICT && self.probe && self.probe_rounds == 0 {
                        self.probe_at = self.probe_at.max(2 * self.vivify_base_wait());
                    }
                    if !STRICT
                        && self.probe
                        && self.given.len() >= PROBE_MIN_GIVEN
                        && assumed == 0
                        && rules.is_empty()
                        && self.linears.is_empty()
                        && !(self.log.is_some() && self.xors_added)
                        && self.conflicts >= self.probe_at
                    {
                        since = 0;
                        self.m.restarts += 1;
                        match self.probe_round() {
                            Vivified::Done => continue,
                            Vivified::Refuted => return Ok(self.refuted(vec![])),
                            Vivified::Unknown => return Ok(Witness::Unknown),
                        }
                    }
                    if !STRICT
                        && self.vivify != Vivify::Off
                        && self.given.len() >= VIVIFY_MIN_GIVEN
                        && assumed == 0
                        && rules.is_empty()
                        && self.linears.is_empty()
                        && !(self.log.is_some() && self.xors_added)
                        && self.conflicts >= self.vivify_at
                    {
                        since = 0;
                        self.m.restarts += 1;
                        match self.vivify_round() {
                            Vivified::Done => continue,
                            Vivified::Refuted => return Ok(self.refuted(vec![])),
                            Vivified::Unknown => return Ok(Witness::Unknown),
                        }
                    }
                    if self.conflicts >= self.reduce_at {
                        self.reduce::<STRICT>()?;
                        self.reduce_at = self.conflicts
                            + if active {
                                REDUCE_UNIT * (self.reductions + 1)
                            } else {
                                READING_REDUCE_UNIT
                            };
                        continue;
                    }
                    if since >= luby(round) * RESTART_UNIT {
                        since = 0;
                        round += 1;
                        self.m.restarts += 1;
                        let keep = if active {
                            self.reusable::<STRICT>(assumed)?
                        } else {
                            assumed
                        };
                        self.cancel(keep);
                        continue;
                    }
                    let mut next = 0;
                    while self.lim.len() < assumed {
                        let p = assumptions[self.lim.len()];
                        match self.value(p) {
                            1 => self.lim.push(self.trail.len()),
                            -1 => {
                                let core = self.failed_core(p)?;
                                return Ok(self.refuted(core));
                            }
                            _ => {
                                next = p;
                                break;
                            }
                        }
                    }
                    let complete = self.trail.len() == self.vars();
                    if !rules.is_empty()
                        && next == 0
                        && (complete
                            || self.m.steps >= ask_at
                            || asked && self.idea >= self.ideas.len())
                    {
                        let before = self.m.steps;
                        let answer = self.consult(rules)?;
                        // Asking takes a fixed share of the work, but for a rule that insists.
                        let insists = !self.ideas.is_empty() && rules.iter().any(|r| r.insists());
                        ask_at = self.m.steps + ASK_SHARE * (self.m.steps - before);
                        asked = insists;
                        match answer {
                            Some(NONE) => {}
                            Some(c) => {
                                met = Some(c);
                                continue;
                            }
                            None if !self.ok => return Ok(self.refuted(vec![])),
                            None => continue,
                        }
                    }
                    if next == 0 {
                        self.m.charge::<STRICT>(self.budget.steps, 1)?;
                        while let Some(&l) = self.ideas.get(self.idea) {
                            self.idea += 1;
                            if !complete && self.value(l) == 0 {
                                next = l;
                                break;
                            }
                        }
                        if complete {
                            return Ok(Witness::Model(
                                (1..self.level.len()).map(|v| self.val[2 * v] > 0).collect(),
                            ));
                        }
                        if self.m.decisions >= self.budget.decisions || self.spent() {
                            return Ok(Witness::Unknown);
                        }
                        let width = match self.branching {
                            Branching::Activity => None,
                            Branching::Residual => Some(0),
                            Branching::Lookahead { width } => Some(width as usize),
                        };
                        next = if next != 0 {
                            next
                        } else if let Some(width) = width {
                            match self.choose(width)? {
                                Choice::Spent => return Ok(Witness::Unknown),
                                Choice::Conflict(c) => {
                                    self.m.decisions += 1;
                                    met = Some(c);
                                    continue;
                                }
                                Choice::Literal(l) => l,
                            }
                        } else {
                            let v = self
                                .next_open::<STRICT>()?
                                .ok_or(Error::InternalInvariant)?;
                            literal(
                                v,
                                match self.target[v] {
                                    0 => self.phase[v],
                                    t => t > 0,
                                },
                            )
                        };
                        self.m.decisions += 1;
                    }
                    self.lim.push(self.trail.len());
                    self.enqueue(next, NONE);
                }
            }
        }
    }

    // ---- cardinality ----

    /// At most `k` of `literals` are true.
    pub fn add_at_most(&mut self, literals: &[i32], k: usize) -> Result<(), Error> {
        self.add_between(literals, 0, k)
    }

    /// At least `k` of `literals` are true.
    pub fn add_at_least(&mut self, literals: &[i32], k: usize) -> Result<(), Error> {
        self.add_between(literals, k, literals.len().max(k))
    }

    /// Exactly `k` of `literals` are true.
    pub fn add_exactly(&mut self, literals: &[i32], k: usize) -> Result<(), Error> {
        self.add_between(literals, k, k)
    }

    /// Between `min` and `max` of `literals` are true, both ends included. Written as clauses
    /// over fresh variables, by halves ([`count`]): neighbours in the list share their first
    /// counts, so a list in a meaningful order (along a map, a timeline) helps the search.
    pub fn add_between(&mut self, literals: &[i32], min: usize, max: usize) -> Result<(), Error> {
        for &l in literals {
            self.admit(l)?;
        }
        let mut vars = self.vars();
        let mut clauses = vec![];
        between(&mut vars, literals, min, max, &mut clauses);
        self.reserve(vars)?;
        for c in &clauses {
            self.add_clause(c)?;
        }
        Ok(())
    }
}

/// Clauses that keep the number of true literals between `min` and `max`, both included.
/// Fresh variables are numbered from `vars + 1`.
pub fn between(
    vars: &mut usize,
    literals: &[i32],
    min: usize,
    max: usize,
    out: &mut Vec<Vec<i32>>,
) {
    let n = literals.len();
    if min > max || min > n {
        out.push(vec![]);
        return;
    }
    let max = max.min(n);
    if min == n || max == 0 {
        out.extend(
            literals
                .iter()
                .map(|&l| vec![if min == n { l } else { -l }]),
        );
        return;
    }
    if min == 1 {
        out.push(literals.to_vec());
        return between(vars, literals, 0, max, out);
    }
    let (up, down) = (max < n, min > 0);
    if !up && !down {
        return;
    }
    // The false ones say the same thing, and may have less to count.
    let top = |up: bool, max: usize, min: usize| if up { max + 1 } else { min };
    if top(up, max, min) > top(down, n - min, n - max) {
        let negated: Vec<i32> = literals.iter().map(|l| -l).collect();
        return between(vars, &negated, n - max, n - min, out);
    }
    let total = count(vars, literals, top(up, max, min), up, down, out);
    if up {
        out.push(vec![-total[max]]);
    }
    if down {
        out.push(vec![total[min - 1]]);
    }
}

/// `total[j]`: at least `j + 1` of `literals` are true, for `j < top`. Forced true by them
/// when `up`, forced false when `down`. Each half counts its own, and the total follows from
/// the two; about `n * log(n)` variables, `top` permitting.
pub fn count(
    vars: &mut usize,
    literals: &[i32],
    top: usize,
    up: bool,
    down: bool,
    out: &mut Vec<Vec<i32>>,
) -> Vec<i32> {
    let n = literals.len();
    if n <= 1 {
        return literals[..n.min(top)].to_vec();
    }
    let (left, right) = literals.split_at(n / 2);
    let a = count(vars, left, top, up, down, out);
    let b = count(vars, right, top, up, down, out);
    let size = n.min(top);
    let total: Vec<i32> = (*vars + 1..=*vars + size).map(|v| v as i32).collect();
    *vars += size;
    for w in total.windows(2) {
        out.push(vec![-w[1], w[0]]);
    }
    for i in 0..=a.len() {
        for j in 0..=b.len() {
            if up && i + j > 0 && i + j <= size {
                // i there and j here: i + j.
                let mut c = vec![total[i + j - 1]];
                c.extend((i > 0).then(|| -a[i - 1]));
                c.extend((j > 0).then(|| -b[j - 1]));
                out.push(c);
            }
            // Not i + 1 there, nor j + 1 here: not i + j + 1. A half cut short at `top`
            // says nothing past it.
            let known =
                |i: usize, half: &[i32], all: &[i32]| i < half.len() || half.len() == all.len();
            if down && i + j < size && known(i, &a, left) && known(j, &b, right) {
                let mut c = vec![-total[i + j]];
                c.extend(a.get(i));
                c.extend(b.get(j));
                out.push(c);
            }
        }
    }
    total
}

/// Whether a sum implies a clause: with every literal of the clause false, `guard` holds and
/// the terms add up to more than `bound` whatever else happens. Shares no code with the
/// search.
pub fn sum_implies(terms: &[(i64, Term)], bound: i64, guard: Option<i32>, clause: &[i32]) -> bool {
    let holds = |l: i32| clause.contains(&-l);
    if guard.is_some_and(|g| !holds(g)) {
        return false;
    }
    let least: i128 = terms
        .iter()
        .map(|&(weight, term)| {
            let (low, high) = match term {
                Term::Literal(l) => (i64::from(holds(l)), i64::from(!holds(-l))),
                Term::Number(n) => {
                    // Read off the clause: which of its literals are about this number.
                    let (mut low, mut high) = (n.min, n.max);
                    for &l in clause {
                        let v = n.min + 1 + i64::from(l.abs()) - i64::from(n.first);
                        if v > n.min && v <= n.max {
                            if l < 0 {
                                low = low.max(v);
                            } else {
                                high = high.min(v - 1);
                            }
                        }
                    }
                    (low, high)
                }
            };
            i128::from(weight) * i128::from(if weight > 0 { low } else { high })
        })
        .sum();
    least > i128::from(bound)
}

/// Whether a parity implies a clause: with every literal of the clause false, the parity
/// is broken whatever else happens. Shares no code with the search.
pub fn xor_implies(literals: &[i32], rhs: bool, clause: &[i32]) -> bool {
    // The parity over the variables themselves, and what the clause fixes them to.
    let mut parity: Vec<(usize, bool)> = vec![];
    let mut rhs = rhs;
    for &l in literals {
        if l == 0 || l == i32::MIN {
            return false;
        }
        rhs ^= l < 0;
        match parity.iter_mut().find(|(v, _)| *v == var(l)) {
            Some((_, odd)) => *odd = !*odd,
            None => parity.push((var(l), true)),
        }
    }
    let mut fixed: Vec<(usize, bool)> = vec![];
    for &l in clause {
        if l == 0 || l == i32::MIN {
            return false;
        }
        match fixed.iter().find(|(v, _)| *v == var(l)) {
            Some(&(_, value)) if value != (l < 0) => return true, // a tautology
            Some(_) => {}
            None => fixed.push((var(l), l < 0)),
        }
    }
    let mut held = false;
    for (v, odd) in parity {
        if odd {
            match fixed.iter().find(|(f, _)| *f == v) {
                Some(&(_, value)) => held ^= value,
                None => return false, // this variable can still settle the parity
            }
        }
    }
    held != rhs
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

/// Steps of the first turn of [`solve_by_turns`].
pub const FIRST_TURN: u64 = 1 << 20;
/// Decisions a turn of the rule that reads the formula must be able to pay for. On two
/// million clauses a reading is six million steps: turns of a few dozen decisions took a
/// third of the work there and decided nothing.
pub const READINGS: u64 = 1 << 10;

/// [`solve`] for a formula of which nothing says whether it calls for
/// [`Branching::Activity`] or for a rule that reads it: either can be a hundred times the
/// other. Two solvers hold the clauses, one per rule, and search in turns of as many steps
/// each, twice as many at each round, until one of them answers. Activity goes first.
///
/// The two share nothing. Turns over one set of learned clauses were measured slower than
/// either rule alone: what activity learns weighs on every try of the lookahead, and what the
/// lookahead learns is forgotten at activity's pace.
///
/// `options.branching` is the rule that reads the formula, and `Activity` there stands for
/// `Lookahead { width: 16 }`. Its solver is loaded at its first turn, and a turn too short
/// for [`READINGS`] of its decisions is left out: a large formula easy for activity is never
/// loaded twice.
///
/// `budget` bounds the two searches together and the metrics are their sum. A model or a
/// refutation is the one of the solver that found it, lemmas included.
pub fn solve_by_turns(
    vars: usize,
    clauses: &[Vec<i32>],
    budget: Budget,
    options: Options,
) -> Result<Attempt, Error> {
    by_turns(vars, clauses, budget, options, FIRST_TURN, READINGS)
}

fn by_turns(
    vars: usize,
    clauses: &[Vec<i32>],
    budget: Budget,
    options: Options,
    first: u64,
    readings: u64,
) -> Result<Attempt, Error> {
    let rules = [
        Branching::Activity,
        match options.branching {
            Branching::Activity => Branching::Lookahead { width: 16 },
            reads => reads,
        },
    ];
    // The least a decision read from the formula costs: every clause, of two literals or
    // more, is read and every open variable ranked.
    let reading = 3 * clauses.len() as u64 + vars as u64;
    let mut solvers: [Option<Solver>; 2] = [None, None];
    // A solver that stopped before the end of its turn has met a limit no turn lifts.
    let mut stopped = [false; 2];
    let mut total = Metrics::default();
    let mut turn = first.max(1);
    loop {
        for reads in [0, 1] {
            if stopped[reads]
                || reads == 1 && !stopped[0] && turn < readings.saturating_mul(reading)
            {
                continue;
            }
            let rest = budget.steps.saturating_sub(total.steps);
            if rest == 0 {
                stopped[reads] = true;
                continue;
            }
            let left = Budget {
                conflicts: budget.conflicts.saturating_sub(total.conflicts),
                decisions: budget.decisions.saturating_sub(total.decisions),
                propagations: budget.propagations.saturating_sub(total.propagations),
                steps: rest.min(turn),
            };
            let solver = match &mut solvers[reads] {
                Some(solver) => solver,
                slot => {
                    let mut solver = Solver::new(Options {
                        branching: rules[reads],
                        ..options
                    });
                    solver.reserve(vars)?;
                    for clause in clauses {
                        solver.add_clause(clause)?;
                    }
                    slot.insert(solver)
                }
            };
            let attempt = solver.resume(&[], left)?;
            let m = attempt.metrics;
            total.conflicts += m.conflicts;
            total.decisions += m.decisions;
            total.propagations += m.propagations;
            total.steps += m.steps;
            total.restarts += m.restarts;
            total.reductions += m.reductions;
            total.tries += m.tries;
            total.vivified += m.vivified;
            total.vivify_tested += m.vivify_tested;
            total.vivify_removed += m.vivify_removed;
            total.vivify_steps += m.vivify_steps;
            total.vivify_rounds += m.vivify_rounds;
            total.probed += m.probed;
            total.probe_facts += m.probe_facts;
            total.probe_steps += m.probe_steps;
            total.probe_rounds += m.probe_rounds;
            if attempt.witness != Witness::Unknown {
                return Ok(Attempt {
                    witness: attempt.witness,
                    metrics: total,
                });
            }
            stopped[reads] = turn >= rest || m.steps < turn;
        }
        if stopped == [true; 2] {
            return Ok(Attempt {
                witness: Witness::Unknown,
                metrics: total,
            });
        }
        turn = turn.saturating_mul(2);
    }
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
/// Invalid literals and unrepresentable dimensions return `Some(false)`
/// before any checks are charged. The caller still bounds input sizes,
/// including the largest variable index in any premise or proof line.
pub fn rup_replay(
    vars: usize,
    clauses: &[Vec<i32>],
    core: &[i32],
    lemmas: &[Vec<i32>],
    checks: &mut u64,
) -> Option<bool> {
    // Reject invalid input before negating the core or sizing the watch lists.
    let max_slots = isize::MAX as usize / std::mem::size_of::<Vec<usize>>();
    let fits = |&l: &i32| l != 0 && l != i32::MIN && var(l) <= vars;
    if vars >= max_slots / 2 || !core.iter().all(fits) {
        return Some(false);
    }
    let Some(last) = lemmas.last() else {
        return Some(false);
    };
    let tidy = |mut c: Vec<i32>| {
        c.sort_unstable();
        c.dedup();
        c
    };
    let closing = tidy(core.iter().map(|l| -l).collect());
    if tidy(last.clone()) != closing {
        return Some(false);
    }
    // A DIMACS header may declare an unused tail of variables. Keep the
    // declared bound for validation, but only size the tables up to the
    // largest referenced index. Proof lines can mention additional variables.
    let mut highest = 0;
    for row in clauses.iter().chain(lemmas) {
        for &l in row {
            if !fits(&l) {
                return Some(false);
            }
            highest = highest.max(var(l));
        }
    }
    // Reserve only a bounded prefix. Replay may stop at the very first row.
    let mut starts = Vec::with_capacity(1 + clauses.len().min(15));
    starts.push(0);
    let mut replay = Replay {
        db: vec![],
        starts,
        watch: vec![vec![]; 2 * (highest + 1)],
        value: vec![0; highest + 1],
        trail: vec![],
        refuted: false,
        checks,
    };
    let mut scratch = Vec::new();
    for c in clauses {
        replay.admit(c, &mut scratch)?;
    }
    for lemma in lemmas {
        if !replay.refuted && !replay.follows(lemma)? {
            return Some(false);
        }
        replay.admit(lemma, &mut scratch)?;
    }
    Some(true)
}

/// The checker's own state: its clauses, two watches each, and the facts that unit
/// propagation gives. Facts are permanent; what a lemma's trial assigns is undone.
struct Replay<'c> {
    // Row i occupies db[starts[i]..starts[i + 1]]. The last offset is
    // always db.len(). A watch keeps its row number across reallocations.
    db: Vec<i32>,
    starts: Vec<usize>,
    watch: Vec<Vec<usize>>,
    value: Vec<i8>,
    trail: Vec<i32>,
    refuted: bool,
    checks: &'c mut u64,
}

fn replay_value(values: &[i8], literal: i32) -> i8 {
    let v = values[var(literal)];
    if literal > 0 { v } else { -v }
}

impl Replay<'_> {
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
                let row = &mut self.db[self.starts[ci]..self.starts[ci + 1]];
                if row[0] == falsified {
                    row.swap(0, 1);
                }
                let other = row[0];
                let value = replay_value(&self.value, other);
                if value > 0 {
                    list[kept] = ci;
                    kept += 1;
                    continue;
                }
                *self.checks = self.checks.checked_sub(row.len() as u64)?;
                if let Some(k) = row[2..]
                    .iter()
                    .position(|&l| replay_value(&self.value, l) >= 0)
                {
                    row.swap(1, k + 2);
                    let moved = row[1];
                    self.watch[idx(moved)].push(ci);
                    continue;
                }
                list[kept] = ci;
                kept += 1;
                if value < 0 {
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
    fn admit(&mut self, input: &[i32], c: &mut Vec<i32>) -> Option<()> {
        // Preserve the sorted, deduplicated form without a heap allocation
        // for the shortest rows.
        match input {
            [] => self.admit_sorted(&mut []),
            &[x] => self.admit_sorted(&mut [x]),
            &[x, y] if x == y => self.admit_sorted(&mut [x]),
            &[x, y] => self.admit_sorted(&mut [x.min(y), x.max(y)]),
            _ => {
                c.clear();
                c.extend_from_slice(input);
                c.sort_unstable();
                c.dedup();
                self.admit_sorted(c)
            }
        }
    }

    fn admit_sorted(&mut self, c: &mut [i32]) -> Option<()> {
        *self.checks = self.checks.checked_sub(c.len() as u64 + 1)?;
        if self.refuted || c.iter().any(|&l| c.binary_search(&-l).is_ok()) {
            return Some(());
        }
        // Watches go on literals that are not false, when there are any.
        c.sort_by_key(|&l| replay_value(&self.value, l) < 0);
        let open = c
            .iter()
            .filter(|&&l| replay_value(&self.value, l) >= 0)
            .count();
        if open == 0 {
            self.refuted = true;
        } else if open == 1 && replay_value(&self.value, c[0]) == 0 {
            let from = self.trail.len();
            self.assign(c[0]);
            self.refuted = self.run(from)?;
        }
        if c.len() >= 2 {
            let row = self.starts.len() - 1;
            self.db.extend_from_slice(c);
            self.starts.push(self.db.len());
            self.watch[idx(c[0])].push(row);
            self.watch[idx(c[1])].push(row);
        }
        Some(())
    }

    /// Reverse unit propagation: assuming the lemma false must end in a conflict.
    fn follows(&mut self, lemma: &[i32]) -> Option<bool> {
        let from = self.trail.len();
        let mut conflict = false;
        for &l in lemma {
            match replay_value(&self.value, l) {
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
