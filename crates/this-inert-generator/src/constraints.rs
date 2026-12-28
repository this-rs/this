//! Constraints a model states over named things, solved exactly.
//!
//! A *fact* is a name that is true or false; a *choice* takes exactly one of its listed
//! values; a *number* is a whole number in a range. Constraints relate them: `any`, `all`,
//! `if` with `then` or `then_any`, `at_most`, `at_least`, `exactly` (counts, or sums with
//! weights and numbers), `all_different`, `allowed`, `odd`, `even`, `connected` (a map in one
//! piece), `apart` (blocks that do not overlap). `sets`, `maps` and `for` write a rule once
//! for many things (`expand.rs`). A request may also ask for several solutions, for the best
//! one (`minimize`, `maximize`), for a different seed (`seed`) and for a drawing of a grid.
//!
//! For enumeration, [`Answer::counts`] and the JSON field `counts` distinguish
//! the number listed from the exact total and the number of optimal solutions.
//! This only reports what the existing checks establish. Hitting the listing
//! limit or asking for extra separation does not establish a total.
//!
//! An explicit linked map with more than 16,384 places (up to 262,144)
//! supports one direct, checked area layout only. A miss returns unknown.
//! Such a map is never compiled for general search.
//!
//! Proofs citing named or expanded constraints include `constraint_refs`
//! alongside their display labels. Both positions start at one. `input`
//! identifies a request rule and `expanded` identifies its instantiated row.
//!
//! Nothing is reported on the search's word:
//! - a solution is reported only once it is checked against every constraint *as written*,
//!   not against the clauses they were compiled to;
//! - "impossible", "no other solution" and "nothing better" are reported as proved only with
//!   a refutation of the constraints involved that a checker accepts: the Harnais's own
//!   checker when their clauses fit its bounds ([`crate::route`]: Hall violation, parity
//!   argument or RUP proof), plain RUP replay ([`cdcl_open::rup_refutes`]) beyond them. Sums
//!   and maps are not written out as clauses: the clauses the search drew from them are each
//!   checked against the sum or the map, then replayed with the rest;
//! - some arguments are led on the request itself, at any size: choices that must all differ
//!   and are too many for their values, parities over facts that contradict each other, and
//!   constraints that only need adding up (`linear.rs`), each checked in whole numbers.
//!
//! When the work allowed to one call runs out first, the answer says what is still open, and
//! how much better than the solution found nothing can be.
//! [`ConstraintTool`] is the harness tool `solve_constraints`; [`run`] is the same for a host
//! that dispatches tool calls itself.
use crate::cdcl_open::{
    self, Branching, Budget, Metrics, Number, Options, Rule as OpenRule, Solver, Source, Term,
    Witness, count, sum_implies,
};
use crate::reach::{Link, Reach};
use crate::route::{self, Rule};
use async_trait::async_trait;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;
use this_harness::constraint_proof::{Checked, Cnf};
use this_harness::{Declaration, Outcome, ToolCall, ToolSpec, Toolbox};

mod answer;
mod argue;
mod around;
mod compile;
mod engine;
mod expand;
mod linear;
mod populate;
mod read;
mod tool;
pub use answer::{Answer, Checker, SolutionCounts};
use answer::{Settled, Status};
use around::Around;
use compile::*;
use engine::{Engine, Found};
use expand::Names;
use linear::{Shown, Tally};
pub use tool::spec;

/// The tool's name, as the model calls it.
pub const TOOL: &str = "solve_constraints";

/// What a request may have.
const FIELDS: [&str; 12] = [
    "sets",
    "maps",
    "choices",
    "numbers",
    "constraints",
    "minimize",
    "maximize",
    "solutions",
    "differ",
    "seed",
    "draw",
    "show",
];

const MAX_NAME: usize = 64;
const MAX_FACTS: usize = 65_536;
const MAX_CHOICES: usize = 4_096;
const MAX_VALUES: usize = 4_096;
const MAX_CONSTRAINTS: usize = 65_536;
const MAX_LITERALS: usize = 1_000_000;

/// Values one number may take, and all of them together: one variable each.
const MAX_NUMBER: i64 = 100_000;
const MAX_NUMBERS: usize = 300_000;
const MAX_WEIGHT: i64 = 1_000_000_000;
const MAX_SOLUTIONS: usize = 20;

/// All the work of one call: every search, every proof and its replay.
const BUDGET: Budget = Budget {
    conflicts: 100_000,
    decisions: 2_000_000,
    propagations: 40_000_000,
    steps: 600_000_000,
};

/// Literals a proof may hold.
const PROOF_LITERALS: u64 = 2_000_000;

/// The bounds of the Harnais's checker: a refutation that fits them is checked there.
const HARNAIS_VARS: usize = 96;
const HARNAIS_CLAUSES: usize = 8_192;

/// Up to this size a hard problem is searched by lookahead, far fewer conflicts on small
/// hard problems; beyond it, by conflict activity.
const LOOKAHEAD_VARS: usize = 256;
const LOOKAHEAD_CLAUSES: usize = 4_096;

/// Conflicts the activity rule gets first on a problem small enough for lookahead. It
/// follows the seed: easy problems, most of them, get a solution that the seed varies.
const FIRST_SLICE: u64 = 2_000;

/// Conflicts a search of the whole problem gets before the best solution is improved on by
/// parts, and conflicts each part gets.
const WHOLE_SLICE: u64 = 1_000;
const PART_SLICE: u64 = 150;

/// Parts in a row that give nothing before the whole is searched again.
const IDLE: usize = 600;

/// How many of the next units of a constraint each one is tied to.
const TIED: usize = 8;

/// `at_most 1` is written pairwise up to this many literals: no extra variable, and the
/// shape the Harnais's matching argument reads.
const PAIRWISE: usize = 16;

/// Literals the clauses of one request may hold, estimated before any is written: the
/// search's budget only starts once they are. About 300 bytes of memory for seven of them.
const MAX_ENCODED: usize = 4_000_000;

/// Literals up to which a count is written as clauses, which helps the search reason about
/// it; a larger one is left to the search to add up.
const MAX_COUNT: usize = 60_000;

/// Characters of solutions listed in the text; the structured result has them all.
const TEXT_SOLUTIONS: usize = 9_000;

/// Names in a message: the first ones when there are many.
fn some_of(names: &[impl AsRef<str>]) -> String {
    let first: Vec<&str> = names.iter().take(12).map(AsRef::as_ref).collect();
    let more = if names.len() > first.len() {
        format!("… ({} in all)", names.len())
    } else {
        String::new()
    };
    first.join(", ") + &more
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Atom {
    Fact(usize),
    /// A choice and the index of one of its values.
    Pick(usize, usize),
    /// A number is this much or more: above its least value, up to its greatest.
    AtLeast(usize, i64),
    /// A number is exactly this, within its range.
    Equal(usize, i64),
    /// Always true: what a comparison comes to when the range settles it.
    Always,
}

/// What a sum adds up.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Item {
    /// 1 when the literal holds.
    Lit(Lit),
    Number(usize),
}

/// A position or a size: a number of the request, or a constant.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Measure {
    Fixed(i64),
    Number(usize),
}

/// Something that takes room: from `from` over `size`, along each axis.
#[derive(Clone, Debug)]
struct Block {
    axes: Vec<(Measure, Measure)>,
    /// It takes room only when this holds.
    present: Option<Lit>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Lit {
    atom: Atom,
    holds: bool,
}

#[derive(Clone, Debug)]
enum Kind {
    Any(Vec<Lit>),
    All(Vec<Lit>),
    If {
        when: Vec<Lit>,
        then: Vec<Lit>,
        any: bool,
    },
    /// When all of `when` hold, between `min` and `max` of the literals do, each listed
    /// position counted.
    Count {
        when: Vec<Lit>,
        min: usize,
        max: usize,
        of: Vec<Lit>,
    },
    /// When all of `when` hold, the weighted sum is within these bounds.
    Sum {
        when: Vec<Lit>,
        min: Option<i64>,
        max: Option<i64>,
        of: Vec<(i64, Item)>,
    },
    /// Every place in use is reached from `from`, or from any other one in use without it,
    /// through places in use and open links.
    Connected {
        places: Vec<Lit>,
        links: Vec<(usize, usize, Option<Lit>)>,
        from: Option<usize>,
    },
    /// No two of these overlap, nor come closer than `gap` along every axis.
    Apart {
        blocks: Vec<Block>,
        gap: i64,
    },
    /// The choices take together one of the rows, given by value index.
    Allowed {
        choices: Vec<usize>,
        rows: Vec<Vec<usize>>,
    },
    AllDifferent(Vec<usize>),
    Parity {
        odd: bool,
        of: Vec<Lit>,
    },
}

#[derive(Clone, Debug)]
struct Constraint {
    /// Index in the original input, before expanding any templates.
    input: usize,
    name: String,
    named: bool,
    /// Which case of its `for` it is: the end of its name.
    case_len: usize,
    kind: Kind,
}

impl Constraint {
    // The full label already contains the case. Track its byte length rather
    // than keeping a second string or splitting on user-supplied brackets.
    fn label_parts(&self) -> (&str, Option<&str>) {
        if self.case_len == 0 {
            return (&self.name, None);
        }
        let end = self.name.len() - 1;
        let start = end - self.case_len;
        (&self.name[..start - 2], Some(&self.name[start..end]))
    }
}

#[derive(Clone, Debug)]
struct Choice {
    name: String,
    values: Vec<String>,
    /// The place of each value in the list.
    at: BTreeMap<String, usize>,
}

#[derive(Clone, Debug)]
struct Range {
    name: String,
    min: i64,
    max: i64,
}

/// A map to show with each solution: the first literal that holds gives a place its symbol.
#[derive(Clone, Debug)]
struct Drawing {
    width: usize,
    cells: Vec<Vec<(char, Lit)>>,
    other: char,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Sense {
    Minimize,
    Maximize,
}

/// A request, read and checked. [`Problem::solve`] answers it.
#[derive(Clone, Debug)]
pub struct Problem {
    // All fields are private and the parsed problem is immutable through
    // the public API. Clones keep this allocation alive, even across moves.
    source: Arc<()>,
    largest_map: Option<usize>,
    facts: Vec<String>,
    fact_at: HashMap<String, usize>,
    choices: Vec<Choice>,
    choice_at: BTreeMap<String, usize>,
    numbers: Vec<Range>,
    number_at: HashMap<String, usize>,
    constraints: Vec<Constraint>,
    local: populate::LocalRules,
    objective: Option<(Sense, Vec<(i64, Item)>)>,
    /// Free optimum validated with both endpoints before any bound is formed.
    ideal: i64,
    solutions: usize,
    /// At least this many facts, choices and numbers differ between two solutions.
    differ: usize,
    draw: Option<Drawing>,
    /// Which facts the text lists: names, or beginnings of names. All of them when empty.
    show: Vec<String>,
    seed: u64,
    /// Values and literals read so far, against [`MAX_LITERALS`].
    counted: usize,
}

impl Problem {
    /// Large linked maps are populated directly. The ordinary compilation
    /// and search limits still apply to every other request.
    fn placement_only(&self) -> bool {
        self.largest_map.is_some_and(|n| n > expand::MAX_PLACES)
    }

    /// Only a direct layout past the previous linked-map limit has a
    /// larger input budget. Never scale up products, grids or general search.
    fn wide_map(&self) -> Option<usize> {
        self.largest_map.filter(|&n| n > expand::MAX_RANGE)
    }

    fn literal_limit(&self) -> usize {
        self.wide_map().map_or(MAX_LITERALS, |n| 16 * n)
    }

    fn truth(&self, a: &Assignment, l: &Lit) -> bool {
        let is = match l.atom {
            Atom::Fact(i) => a.facts[i],
            Atom::Pick(c, j) => a.picks[c] == j,
            Atom::AtLeast(n, v) => a.numbers[n] >= v,
            Atom::Equal(n, v) => a.numbers[n] == v,
            Atom::Always => true,
        };
        is == l.holds
    }

    fn total(&self, a: &Assignment, of: &[(i64, Item)]) -> i128 {
        of.iter()
            .map(|(weight, item)| {
                i128::from(*weight)
                    * match item {
                        Item::Lit(l) => i128::from(self.truth(a, l)),
                        Item::Number(n) => i128::from(a.numbers[*n]),
                    }
            })
            .sum()
    }

    fn measured(a: &Assignment, m: Measure) -> i64 {
        match m {
            Measure::Fixed(v) => v,
            Measure::Number(n) => a.numbers[n],
        }
    }

    fn count(&self, a: &Assignment, of: &[Lit]) -> usize {
        of.iter().filter(|l| self.truth(a, l)).count()
    }

    /// Whether the assignment gives every fact a value, every choice one of its values and
    /// every number one of its range, and satisfies every constraint, read from the constraints as written.
    fn satisfied(&self, a: &Assignment) -> bool {
        let shaped = a.facts.len() == self.facts.len()
            && a.picks.len() == self.choices.len()
            && a.picks
                .iter()
                .zip(&self.choices)
                .all(|(&j, c)| j < c.values.len())
            && a.numbers.len() == self.numbers.len()
            && a.numbers
                .iter()
                .zip(&self.numbers)
                .all(|(v, n)| (n.min..=n.max).contains(v));
        shaped
            && self.local.satisfied(self, a)
            && self.constraints.iter().all(|c| match &c.kind {
                Kind::Any(of) => self.count(a, of) > 0,
                Kind::All(of) => self.count(a, of) == of.len(),
                Kind::If { when, then, any } => {
                    let done = if *any {
                        self.count(a, then) > 0
                    } else {
                        self.count(a, then) == then.len()
                    };
                    self.count(a, when) < when.len() || done
                }
                Kind::Count { when, min, max, of } => {
                    self.count(a, when) < when.len() || (*min..=*max).contains(&self.count(a, of))
                }
                Kind::Sum { when, min, max, of } => {
                    let total = self.total(a, of);
                    self.count(a, when) < when.len()
                        || min.is_none_or(|m| total >= i128::from(m))
                            && max.is_none_or(|m| total <= i128::from(m))
                }
                Kind::Connected {
                    places,
                    links,
                    from,
                    ..
                } => self.in_one_piece(a, places, links, *from),
                Kind::Apart { blocks, gap } => {
                    let here: Vec<&Block> = blocks
                        .iter()
                        .filter(|b| b.present.is_none_or(|l| self.truth(a, &l)))
                        .collect();
                    // Two of them are apart when one ends, gap included, before the other
                    // starts, along some axis.
                    let clear = |b: &Block, c: &Block| {
                        b.axes.iter().zip(&c.axes).any(|(&(x, w), &(y, _))| {
                            Self::measured(a, x) + Self::measured(a, w) + gap
                                <= Self::measured(a, y)
                        })
                    };
                    here.iter()
                        .enumerate()
                        .all(|(i, b)| here[i + 1..].iter().all(|c| clear(b, c) || clear(c, b)))
                }
                Kind::Allowed { choices, rows } => rows
                    .iter()
                    .any(|row| row.iter().zip(choices).all(|(&j, &c)| a.picks[c] == j)),
                Kind::AllDifferent(choices) => {
                    let mut seen = BTreeSet::new();
                    choices
                        .iter()
                        .all(|&c| seen.insert(self.choices[c].values[a.picks[c]].as_str()))
                }
                Kind::Parity { odd, of } => (self.count(a, of) % 2 == 1) == *odd,
            })
    }

    /// A walk over the places in use, from the one asked for or from the first.
    fn in_one_piece(
        &self,
        a: &Assignment,
        places: &[Lit],
        links: &[(usize, usize, Option<Lit>)],
        from: Option<usize>,
    ) -> bool {
        let used: Vec<bool> = places.iter().map(|l| self.truth(a, l)).collect();
        let Some(first) = used.iter().position(|&u| u) else {
            return true;
        };
        let start = from.unwrap_or(first);
        let mut next: Vec<Vec<usize>> = vec![vec![]; places.len()];
        for &(p, q, open) in links {
            if used[p] && used[q] && open.is_none_or(|l| self.truth(a, &l)) {
                next[p].push(q);
                next[q].push(p);
            }
        }
        let mut reached = vec![false; places.len()];
        let mut todo = vec![];
        if used[start] {
            reached[start] = true;
            todo.push(start);
        }
        while let Some(p) = todo.pop() {
            for &q in &next[p] {
                if !std::mem::replace(&mut reached[q], true) {
                    todo.push(q);
                }
            }
        }
        reached == used
    }

    /// What the objective comes to, as it is stated.
    fn value(&self, a: &Assignment) -> Option<i64> {
        let (_, of) = self.objective.as_ref()?;
        i64::try_from(self.total(a, of)).ok()
    }

    /// The objective as a cost to bring down, from 0 where nothing better can be conceived:
    /// for plain literals, the true ones of `minimize` and the false ones of `maximize`.
    fn cost(&self, a: &Assignment) -> Option<i64> {
        let (sense, _) = self.objective.as_ref()?;
        let value = self.value(a)?;
        match sense {
            Sense::Minimize => value.checked_sub(self.ideal),
            Sense::Maximize => self.ideal.checked_sub(value),
        }
    }

    /// Missing or unrepresentable costs must never certify a zero-cost optimum.
    fn objective_cost(&self, a: &Assignment) -> Result<i64, cdcl_open::Error> {
        self.cost(a)
            .filter(|&cost| cost >= 0)
            .ok_or(cdcl_open::Error::InternalInvariant)
    }

    /// Whether the text writes this name out.
    fn shows(&self, name: &str) -> bool {
        self.show.is_empty()
            || self.show.iter().any(|s| match s.strip_suffix('*') {
                Some(start) => name.starts_with(start),
                None => s == name,
            })
    }

    /// The objective's value at a cost.
    fn value_at(&self, cost: i64) -> i64 {
        let ideal = self.ideal;
        match self.objective {
            Some((Sense::Maximize, _)) => ideal - cost,
            _ => ideal + cost,
        }
    }

    /// Whether the objective only counts literals, one each.
    fn counts_literals(&self) -> bool {
        self.objective
            .as_ref()
            .is_some_and(|(_, of)| of.iter().all(|t| matches!(t, (1, Item::Lit(_)))))
    }
}

/// A value for every fact and every number, and a value index for every choice.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Assignment {
    facts: Vec<bool>,
    picks: Vec<usize>,
    numbers: Vec<i64>,
}

/// Read the arguments of a `solve_constraints` call and answer them.
pub fn run(arguments: &Value) -> Outcome {
    match Problem::parse(arguments) {
        Err(e) => Outcome::invalid_arguments(format!("{TOOL}: {e}"), "invalid constraints"),
        Ok(problem) => problem.solve().outcome(&problem),
    }
}

/// `solve_constraints` as a toolbox of its own.
#[derive(Clone, Copy, Debug, Default)]
pub struct ConstraintTool;

#[async_trait(?Send)]
impl Toolbox for ConstraintTool {
    fn specs(&self) -> Vec<ToolSpec> {
        vec![spec()]
    }

    fn declarations(&self) -> Vec<Declaration> {
        vec![Declaration::reads(TOOL)]
    }

    async fn call(&self, call: &ToolCall) -> Outcome {
        if call.name != TOOL {
            return Outcome::refused(format!("this toolbox only has {TOOL}"), "unknown tool");
        }
        run(&call.arguments)
    }
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod world_tests;
