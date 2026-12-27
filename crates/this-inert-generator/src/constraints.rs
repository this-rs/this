//! Constraints a model states over named facts and choices, solved exactly.
//!
//! A *fact* is a name that is true or false; a *choice* takes exactly one of its listed
//! values. Constraints relate them: `any`, `all`, `if` with `then` or `then_any`, `at_most`,
//! `at_least`, `exactly`, `all_different`, `odd`, `even`. A request may also ask for several
//! solutions, for the cheapest one (`minimize`, `maximize`) and for a different one (`seed`).
//!
//! Nothing is reported on the search's word:
//! - a solution is reported only once it is checked against every constraint *as written*,
//!   not against the clauses they were compiled to;
//! - "impossible", "no other solution" and "nothing better" are reported as proved only with
//!   a refutation of the clauses of the constraints involved that a checker replays: the
//!   Harnais's own checker when they fit its bounds ([`crate::route`]: Hall violation, parity
//!   argument or RUP proof), plain RUP replay ([`cdcl_open::rup_refutes`]) beyond them. Choices
//!   that must all differ and are too many for their values, and parities over facts that
//!   contradict each other, are also looked for on the request itself, at any size: the
//!   Harnais checks what is found when it fits, a count or a sum on the request otherwise.
//!
//! When the work allowed to one call runs out first, the answer says what is still open.
//! [`ConstraintTool`] is the harness tool `solve_constraints`; [`run`] is the same for a host
//! that dispatches tool calls itself.
use crate::cdcl_open::{self, Branching, Budget, Metrics, Options, Solver, Witness};
use crate::route::{self, Rule};
use async_trait::async_trait;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use this_harness::constraint_proof::{Checked, Cnf};
use this_harness::{Declaration, Outcome, ToolCall, ToolSpec, Toolbox};

/// The tool's name, as the model calls it.
pub const TOOL: &str = "solve_constraints";

const MAX_NAME: usize = 64;
const MAX_FACTS: usize = 4_096;
const MAX_CHOICES: usize = 512;
const MAX_VALUES: usize = 256;
const MAX_CONSTRAINTS: usize = 4_096;
const MAX_LITERALS: usize = 65_536;
const MAX_SOLUTIONS: usize = 20;
/// All the work of one call: every search, every proof and its replay.
const BUDGET: Budget = Budget {
    conflicts: 100_000,
    decisions: 2_000_000,
    propagations: 20_000_000,
    steps: 300_000_000,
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
/// `at_most 1` is written pairwise up to this many literals: no extra variable, and the
/// shape the Harnais's matching argument reads.
const PAIRWISE: usize = 16;
/// Literals the clauses of one request may hold, estimated before any is written: the
/// search's budget only starts once they are. About 300 bytes of memory for seven of them.
const MAX_ENCODED: usize = 4_000_000;
/// Characters of solutions listed in the text; the structured result has them all.
const TEXT_SOLUTIONS: usize = 9_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Atom {
    Fact(usize),
    /// A choice and the index of one of its values.
    Pick(usize, usize),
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
    /// Between `min` and `max` of the literals hold, each listed position counted.
    Count {
        min: usize,
        max: usize,
        of: Vec<Lit>,
    },
    AllDifferent(Vec<usize>),
    Parity {
        odd: bool,
        of: Vec<Lit>,
    },
}

#[derive(Clone, Debug)]
struct Constraint {
    name: String,
    named: bool,
    kind: Kind,
}

#[derive(Clone, Debug)]
struct Choice {
    name: String,
    values: Vec<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Sense {
    Minimize,
    Maximize,
}

/// Parities a request states, each as its constraint and its place among that one's.
type Parities = Vec<(usize, usize)>;

/// A request, read and checked. [`Problem::solve`] answers it.
#[derive(Clone, Debug)]
pub struct Problem {
    facts: Vec<String>,
    fact_at: BTreeMap<String, usize>,
    choices: Vec<Choice>,
    choice_at: BTreeMap<String, usize>,
    constraints: Vec<Constraint>,
    objective: Option<(Sense, Vec<Lit>)>,
    solutions: usize,
    seed: u64,
    /// Values and literals read so far, against [`MAX_LITERALS`].
    counted: usize,
}

fn name_of(raw: &str) -> Result<String, &'static str> {
    let name = raw.trim();
    if name.is_empty() {
        return Err("a name cannot be empty");
    }
    if name.chars().count() > MAX_NAME {
        return Err("a name has at most 64 characters");
    }
    if name.contains(['=', '!']) || name.chars().any(char::is_control) {
        return Err("a name cannot contain '=', '!' or control characters");
    }
    Ok(name.to_string())
}

impl Problem {
    /// Read a request. The error says what to change, in terms of the request.
    pub fn parse(request: &Value) -> Result<Self, String> {
        const FIELDS: [&str; 6] = [
            "choices",
            "constraints",
            "minimize",
            "maximize",
            "solutions",
            "seed",
        ];
        let fields = request
            .as_object()
            .ok_or("the arguments are a JSON object")?;
        if let Some(k) = fields.keys().find(|k| !FIELDS.contains(&k.as_str())) {
            return Err(format!(
                "unknown field \"{k}\"; the fields are {}",
                FIELDS.join(", ")
            ));
        }
        let mut p = Problem {
            facts: vec![],
            fact_at: BTreeMap::new(),
            choices: vec![],
            choice_at: BTreeMap::new(),
            constraints: vec![],
            objective: None,
            solutions: 1,
            seed: 0,
            counted: 0,
        };
        if let Some(choices) = fields.get("choices") {
            p.read_choices(choices)?;
        }
        let none = vec![];
        let constraints = match fields.get("constraints") {
            None => &none,
            Some(c) => c
                .as_array()
                .ok_or("\"constraints\" is a list of constraint objects")?,
        };
        if constraints.len() > MAX_CONSTRAINTS {
            return Err(format!("at most {MAX_CONSTRAINTS} constraints"));
        }
        for (i, c) in constraints.iter().enumerate() {
            let c = p.constraint(i, c)?;
            p.constraints.push(c);
        }
        p.objective = match (fields.get("minimize"), fields.get("maximize")) {
            (Some(_), Some(_)) => return Err("give \"minimize\" or \"maximize\", not both".into()),
            (Some(v), None) => Some((Sense::Minimize, p.literals(v, "\"minimize\"")?)),
            (None, Some(v)) => Some((Sense::Maximize, p.literals(v, "\"maximize\"")?)),
            (None, None) => None,
        };
        if let Some(n) = fields.get("solutions") {
            let n = n
                .as_u64()
                .filter(|n| (1..=MAX_SOLUTIONS as u64).contains(n))
                .ok_or(format!(
                    "\"solutions\" is a whole number from 1 to {MAX_SOLUTIONS}"
                ))?;
            p.solutions = n as usize;
        }
        if let Some(seed) = fields.get("seed") {
            p.seed = seed
                .as_u64()
                .ok_or("\"seed\" is a whole number, 0 or more")?;
        }
        p.fits()?;
        Ok(p)
    }

    /// Refuse a request whose clauses would not fit in memory, naming what weighs most.
    fn fits(&self) -> Result<(), String> {
        let constraints = self.constraints.iter().enumerate().map(|(i, c)| {
            let name = if c.named {
                format!("constraint {} (\"{}\")", i + 1, c.name)
            } else {
                format!("constraint {}", i + 1)
            };
            (name, self.weight(&c.kind))
        });
        let objective = self.objective.iter().map(|(sense, of)| {
            let name = match sense {
                Sense::Minimize => "\"minimize\"",
                Sense::Maximize => "\"maximize\"",
            };
            (name.to_string(), network_weight(of.len()))
        });
        let (mut total, mut heaviest) = (0usize, (String::new(), 0));
        for (name, weight) in constraints.chain(objective) {
            total = total.saturating_add(weight);
            if weight > heaviest.1 {
                heaviest = (name, weight);
            }
        }
        if total <= MAX_ENCODED {
            return Ok(());
        }
        Err(format!(
            "the request is too large once written out; {} weighs most: list fewer literals \
             in it, or split it",
            heaviest.0
        ))
    }

    /// Literals of the clauses a constraint compiles to, estimated from above.
    fn weight(&self, kind: &Kind) -> usize {
        match kind {
            Kind::Any(of) | Kind::All(of) => of.len(),
            Kind::If { when, then, any } => {
                if *any {
                    when.len() + then.len()
                } else {
                    then.len().saturating_mul(when.len() + 1)
                }
            }
            Kind::Count { min, max, of } => {
                let n = of.len();
                let least = if *min > 1 && *min <= n {
                    at_most_weight(n, n - min)
                } else {
                    n
                };
                least.saturating_add(at_most_weight(n, *max))
            }
            // For each value, at most one of the choices listed: pairwise up to PAIRWISE.
            Kind::AllDifferent(choices) => choices
                .iter()
                .map(|&c| self.choices[c].values.len() * PAIRWISE)
                .fold(0, usize::saturating_add),
            Kind::Parity { of, .. } => of.len() * 12,
        }
    }

    /// Choices of an `all_different` with fewer values between them than they are, read from
    /// the request itself: no bound on the clauses applies. None of them can be dropped: the
    /// others, reached from the one left out by moving choices around, then all find a place.
    /// Work is taken from `fuel`; nothing is said when it runs out.
    fn crowded(&self, choices: &[usize], fuel: &mut u64) -> Option<Vec<usize>> {
        let names: Vec<usize> = choices
            .iter()
            .copied()
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect();
        let mut ids: BTreeMap<&str, usize> = BTreeMap::new();
        let mut open: Vec<Vec<usize>> = Vec::with_capacity(names.len());
        for &c in &names {
            let values = &self.choices[c].values;
            *fuel = fuel.checked_sub(values.len() as u64)?;
            let mut row = Vec::with_capacity(values.len());
            for v in values {
                let next = ids.len();
                row.push(*ids.entry(v).or_insert(next));
            }
            open.push(row);
        }
        let mut taken: Vec<Option<usize>> = vec![None; ids.len()];
        for i in 0..names.len() {
            // Breadth first over the values within reach; `via[v]` is the choice that led to v.
            let mut via: Vec<Option<usize>> = vec![None; ids.len()];
            let mut place: Vec<Option<usize>> = vec![None; names.len()];
            for (v, holder) in taken.iter().enumerate() {
                if let Some(h) = holder {
                    place[*h] = Some(v);
                }
            }
            let mut reached = vec![i];
            let mut at = 0;
            let mut free = None;
            'reach: while at < reached.len() {
                let c = reached[at];
                at += 1;
                *fuel = fuel.checked_sub(open[c].len() as u64 + 1)?;
                for &v in &open[c] {
                    if via[v].is_some() {
                        continue;
                    }
                    via[v] = Some(c);
                    match taken[v] {
                        Some(holder) => reached.push(holder),
                        None => {
                            free = Some(v);
                            break 'reach;
                        }
                    }
                }
            }
            let Some(mut v) = free else {
                let mut set: Vec<usize> = reached.iter().map(|&c| names[c]).collect();
                set.sort_unstable();
                return self.is_crowded(&set).then_some(set);
            };
            while let Some(c) = via[v] {
                taken[v] = Some(c);
                match place[c] {
                    Some(left) => v = left,
                    None => break,
                }
            }
        }
        None
    }

    /// The certificate, checked without the matching: distinct choices, fewer values.
    fn is_crowded(&self, set: &[usize]) -> bool {
        let distinct: BTreeSet<usize> = set.iter().copied().collect();
        let values: BTreeSet<&str> = distinct
            .iter()
            .flat_map(|&c| self.choices[c].values.iter().map(String::as_str))
            .collect();
        distinct.len() == set.len() && values.len() < set.len()
    }

    /// Choices as `{"name": ["value", …]}` or as `[{"name": …, "values": […]}]`.
    fn read_choices(&mut self, choices: &Value) -> Result<(), String> {
        const SHAPE: &str = "\"choices\" lists each choice with its values: \
                             [{\"name\": \"boss_room\", \"values\": [\"crypt\", \"tower\"]}]";
        let pairs: Vec<(&str, &Value)> = match choices {
            Value::Object(map) => map.iter().map(|(k, v)| (k.as_str(), v)).collect(),
            Value::Array(list) => list
                .iter()
                .map(|c| {
                    let name = c.get("name").and_then(Value::as_str);
                    let values = c.get("values");
                    let exact = c.as_object().is_some_and(|o| o.len() == 2);
                    name.zip(values).filter(|_| exact).ok_or(SHAPE)
                })
                .collect::<Result<_, _>>()?,
            _ => return Err(SHAPE.into()),
        };
        if pairs.len() > MAX_CHOICES {
            return Err(format!("at most {MAX_CHOICES} choices"));
        }
        for (raw, values) in pairs {
            let name = name_of(raw).map_err(|e| format!("choice \"{raw}\": {e}"))?;
            if self.choice_at.contains_key(&name) {
                return Err(format!("the choice \"{name}\" is declared twice"));
            }
            let values = values
                .as_array()
                .filter(|v| !v.is_empty() && v.len() <= MAX_VALUES)
                .ok_or(format!(
                    "choice \"{name}\": its values are a list of 1 to {MAX_VALUES} names"
                ))?;
            let mut list: Vec<String> = Vec::with_capacity(values.len());
            for v in values {
                let v = v
                    .as_str()
                    .ok_or(format!("choice \"{name}\": each value is a string"))?;
                let v = name_of(v).map_err(|e| format!("choice \"{name}\", value \"{v}\": {e}"))?;
                if list.contains(&v) {
                    return Err(format!(
                        "choice \"{name}\": the value \"{v}\" is listed twice"
                    ));
                }
                list.push(v);
            }
            self.counted += list.len();
            self.choice_at.insert(name.clone(), self.choices.len());
            self.choices.push(Choice { name, values: list });
        }
        if self.counted > MAX_LITERALS {
            return Err(format!("at most {MAX_LITERALS} values and literals in all"));
        }
        Ok(())
    }

    fn declared(&self) -> String {
        if self.choices.is_empty() {
            "no choice is declared: declare it in \"choices\"".into()
        } else {
            let names: Vec<&str> = self.choices.iter().map(|c| c.name.as_str()).collect();
            format!("declared choices: {}", names.join(", "))
        }
    }

    fn literal(&mut self, value: &Value, at: &str) -> Result<Lit, String> {
        let raw = value.as_str().ok_or_else(|| {
            format!("{at}: each literal is a string: \"lit\", \"!lit\" or \"choice=value\"")
        })?;
        self.counted += 1;
        if self.counted > MAX_LITERALS {
            return Err(format!("at most {MAX_LITERALS} values and literals in all"));
        }
        let (holds, body) = match raw.trim_start().strip_prefix('!') {
            Some(rest) => (false, rest),
            None => (true, raw),
        };
        if let Some((choice, value)) = body.split_once('=') {
            let (choice, value) = (choice.trim(), value.trim());
            let Some(&c) = self.choice_at.get(choice) else {
                return Err(format!(
                    "{at}: \"{choice}\" in \"{raw}\" is not a declared choice ({})",
                    self.declared()
                ));
            };
            let Some(j) = self.choices[c].values.iter().position(|v| v == value) else {
                return Err(format!(
                    "{at}: \"{value}\" is not a value of \"{choice}\" (its values: {})",
                    self.choices[c].values.join(", ")
                ));
            };
            return Ok(Lit {
                atom: Atom::Pick(c, j),
                holds,
            });
        }
        let name = name_of(body).map_err(|e| format!("{at}: \"{raw}\": {e}"))?;
        if self.choice_at.contains_key(&name) {
            return Err(format!(
                "{at}: \"{name}\" is a choice: write \"{name}=<one of its values>\""
            ));
        }
        let i = match self.fact_at.get(&name) {
            Some(&i) => i,
            None => {
                if self.facts.len() == MAX_FACTS {
                    return Err(format!("at most {MAX_FACTS} facts"));
                }
                self.fact_at.insert(name.clone(), self.facts.len());
                self.facts.push(name);
                self.facts.len() - 1
            }
        };
        Ok(Lit {
            atom: Atom::Fact(i),
            holds,
        })
    }

    fn literals(&mut self, value: &Value, at: &str) -> Result<Vec<Lit>, String> {
        let list = value
            .as_array()
            .ok_or_else(|| format!("{at}: a list of literals"))?;
        list.iter().map(|v| self.literal(v, at)).collect()
    }

    fn constraint(&mut self, i: usize, value: &Value) -> Result<Constraint, String> {
        const KINDS: [&str; 9] = [
            "any",
            "all",
            "if",
            "at_most",
            "at_least",
            "exactly",
            "all_different",
            "odd",
            "even",
        ];
        let at = format!("constraint {}", i + 1);
        let fields = value.as_object().ok_or_else(|| {
            format!("{at}: an object such as {{\"name\": \"few traps\", \"at_most\": 2, \"of\": [\"a\", \"b\", \"c\"]}}")
        })?;
        let named = fields.contains_key("name");
        let name = match fields.get("name") {
            None => format!("#{}", i + 1),
            Some(n) => n
                .as_str()
                .map(str::trim)
                .filter(|n| !n.is_empty() && n.chars().count() <= 80)
                .ok_or_else(|| format!("{at}: \"name\" is a short text"))?
                .to_string(),
        };
        let at = if named {
            format!("{at} (\"{name}\")")
        } else {
            at
        };
        let kinds: Vec<&str> = KINDS
            .into_iter()
            .filter(|k| fields.contains_key(*k))
            .collect();
        let [kind] = kinds[..] else {
            let found = if kinds.is_empty() {
                "none".to_string()
            } else {
                kinds.join(", ")
            };
            return Err(format!(
                "{at}: give exactly one of {} (found: {found})",
                KINDS.join(", ")
            ));
        };
        let allowed: Vec<&str> = match kind {
            "if" => vec!["name", "if", "then", "then_any"],
            "at_most" | "at_least" | "exactly" => vec!["name", kind, "of"],
            _ => vec!["name", kind],
        };
        if let Some(k) = fields.keys().find(|k| !allowed.contains(&k.as_str())) {
            return Err(format!(
                "{at}: \"{k}\" does not go with \"{kind}\" (its fields: {})",
                allowed.join(", ")
            ));
        }
        let kind = match kind {
            "any" => Kind::Any(self.literals(&fields["any"], &at)?),
            "all" => Kind::All(self.literals(&fields["all"], &at)?),
            "if" => {
                let when = self.literals(&fields["if"], &at)?;
                let (then, any) = match (fields.get("then"), fields.get("then_any")) {
                    (Some(t), None) => (self.literals(t, &at)?, false),
                    (None, Some(t)) => (self.literals(t, &at)?, true),
                    _ => {
                        return Err(format!(
                            "{at}: \"if\" goes with \"then\" (all of them hold) or \
                             \"then_any\" (at least one holds), one of the two"
                        ));
                    }
                };
                Kind::If { when, then, any }
            }
            "at_most" | "at_least" | "exactly" => {
                let k = fields[kind]
                    .as_u64()
                    .filter(|k| *k <= MAX_LITERALS as u64)
                    .ok_or_else(|| format!("{at}: \"{kind}\" is a whole number"))?
                    as usize;
                let of = fields.get("of").ok_or_else(|| {
                    format!("{at}: \"{kind}\" counts the literals listed in \"of\"")
                })?;
                let of = self.literals(of, &at)?;
                let (min, max) = match kind {
                    "at_most" => (0, k),
                    "at_least" => (k, usize::MAX),
                    _ => (k, k),
                };
                Kind::Count { min, max, of }
            }
            "all_different" => {
                let names = fields["all_different"]
                    .as_array()
                    .ok_or_else(|| format!("{at}: \"all_different\" lists choices"))?;
                let mut choices = vec![];
                for n in names {
                    self.counted += 1;
                    let n = n
                        .as_str()
                        .map(str::trim)
                        .ok_or_else(|| format!("{at}: \"all_different\" lists choice names"))?;
                    let Some(&c) = self.choice_at.get(n) else {
                        return Err(format!(
                            "{at}: \"{n}\" is not a declared choice ({})",
                            self.declared()
                        ));
                    };
                    choices.push(c);
                }
                if self.counted > MAX_LITERALS {
                    return Err(format!("at most {MAX_LITERALS} values and literals in all"));
                }
                Kind::AllDifferent(choices)
            }
            parity => Kind::Parity {
                odd: parity == "odd",
                of: self.literals(&fields[parity], &at)?,
            },
        };
        Ok(Constraint { name, named, kind })
    }

    /// The parities a constraint states over facts, the facts it sets outright included:
    /// each a list of literals and whether an odd number of them hold. None when it names a
    /// choice, whose values are not free of each other.
    fn parities(&self, i: usize) -> Vec<(Vec<Lit>, bool)> {
        let (of, whole) = match &self.constraints[i].kind {
            Kind::Parity { odd, of } => (of, Some(*odd)),
            Kind::All(of) => (of, None),
            Kind::Any(of) if of.len() == 1 => (of, None),
            _ => return vec![],
        };
        if of.iter().any(|l| matches!(l.atom, Atom::Pick(..))) {
            return vec![];
        }
        match whole {
            Some(odd) => vec![(of.clone(), odd)],
            None => of.iter().map(|&l| (vec![l], true)).collect(),
        }
    }

    /// Parities, each named by its constraint and its place there, that sum to `0 = 1`, among
    /// those of some constraints. Elimination on the request itself, so no bound on the
    /// clauses applies. Work is taken from `fuel`: `None` when it runs out, `Some(None)` when
    /// the parities are consistent.
    fn contradiction(&self, among: &[usize], fuel: &mut u64) -> Option<Option<Parities>> {
        let mut column: BTreeMap<Atom, usize> = BTreeMap::new();
        let mut rows = vec![];
        for &i in among {
            for (k, (of, odd)) in self.parities(i).into_iter().enumerate() {
                for l in &of {
                    let next = column.len();
                    column.entry(l.atom).or_insert(next);
                }
                rows.push(((i, k), of, odd));
            }
        }
        let (left, sums) = (column.len().div_ceil(64), rows.len().div_ceil(64));
        *fuel = fuel.checked_sub((rows.len() * (left + sums)) as u64)?;
        // One row of the basis per leading column, each with the parities it is the sum of.
        type Row = (Vec<u64>, Vec<u64>, bool);
        let mut basis: Vec<Option<Row>> = vec![None; column.len()];
        for (at, (_, of, odd)) in rows.iter().enumerate() {
            let (mut set, mut sum, mut odd) = (vec![0u64; left], vec![0u64; sums], *odd);
            for l in of {
                let c = column[&l.atom];
                set[c / 64] ^= 1 << (c % 64);
                odd ^= !l.holds;
            }
            sum[at / 64] |= 1 << (at % 64);
            loop {
                let lead = set.iter().position(|&w| w != 0);
                let Some(lead) = lead.map(|w| w * 64 + set[w].trailing_zeros() as usize) else {
                    if odd {
                        let used = (0..rows.len()).filter(|j| sum[j / 64] >> (j % 64) & 1 == 1);
                        return Some(Some(used.map(|j| rows[j].0).collect()));
                    }
                    break;
                };
                let Some((other, parts, right)) = &basis[lead] else {
                    basis[lead] = Some((set, sum, odd));
                    break;
                };
                *fuel = fuel.checked_sub((left + sums) as u64)?;
                set.iter_mut().zip(other).for_each(|(a, b)| *a ^= b);
                sum.iter_mut().zip(parts).for_each(|(a, b)| *a ^= b);
                odd ^= right;
            }
        }
        Some(None)
    }

    /// The certificate, checked without the elimination: distinct parities of the request in
    /// which every fact comes an even number of times, and that ask for an odd total.
    fn is_contradiction(&self, parities: &[(usize, usize)]) -> bool {
        let distinct: BTreeSet<_> = parities.iter().collect();
        let (mut left, mut total) = (BTreeSet::new(), false);
        for &(i, k) in parities {
            let Some((of, odd)) = self.parities(i).into_iter().nth(k) else {
                return false;
            };
            total ^= odd;
            for l in of {
                total ^= !l.holds;
                if !left.remove(&l.atom) {
                    left.insert(l.atom);
                }
            }
        }
        distinct.len() == parities.len() && left.is_empty() && total
    }

    /// Constraints over facts whose parities contradict each other, none of which can be
    /// dropped: without any one, elimination finds the others consistent, hence satisfiable.
    fn odd_ones(&self, fuel: &mut u64) -> Option<(Vec<usize>, bool)> {
        let of = |p: Parities| -> Vec<usize> {
            let set: BTreeSet<usize> = p.into_iter().map(|(i, _)| i).collect();
            set.into_iter().collect()
        };
        let all: Vec<usize> = (0..self.constraints.len()).collect();
        let found = self.contradiction(&all, fuel)??;
        if !self.is_contradiction(&found) {
            return None;
        }
        let mut set = of(found);
        let mut smallest = true;
        for i in set.clone() {
            if !set.contains(&i) {
                continue;
            }
            let rest: Vec<usize> = set.iter().copied().filter(|&j| j != i).collect();
            match self.contradiction(&rest, fuel) {
                Some(Some(p)) if self.is_contradiction(&p) => set = of(p),
                Some(None) => {}
                _ => smallest = false,
            }
        }
        Some((set, smallest))
    }

    /// Solve, within the work allowed to one call.
    pub fn solve(&self) -> Answer {
        let mut engine = Engine::new(self);
        match engine.answer() {
            Ok(answer) => answer,
            // The solver refuses only malformed input, which compiling never builds.
            Err(_) => Answer::unknown(engine.spent),
        }
    }

    // ---- reading an assignment against the constraints as written ----

    fn truth(&self, a: &Assignment, l: &Lit) -> bool {
        let is = match l.atom {
            Atom::Fact(i) => a.facts[i],
            Atom::Pick(c, j) => a.picks[c] == j,
        };
        is == l.holds
    }

    fn count(&self, a: &Assignment, of: &[Lit]) -> usize {
        of.iter().filter(|l| self.truth(a, l)).count()
    }

    /// Whether the assignment gives every fact a value and every choice one of its values,
    /// and satisfies every constraint, read from the constraints as written.
    fn satisfied(&self, a: &Assignment) -> bool {
        let shaped = a.facts.len() == self.facts.len()
            && a.picks.len() == self.choices.len()
            && a.picks
                .iter()
                .zip(&self.choices)
                .all(|(&j, c)| j < c.values.len());
        shaped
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
                Kind::Count { min, max, of } => (*min..=*max).contains(&self.count(a, of)),
                Kind::AllDifferent(choices) => {
                    let mut seen = BTreeSet::new();
                    choices
                        .iter()
                        .all(|&c| seen.insert(self.choices[c].values[a.picks[c]].as_str()))
                }
                Kind::Parity { odd, of } => (self.count(a, of) % 2 == 1) == *odd,
            })
    }

    /// The objective's cost: true literals of `minimize`, false literals of `maximize`.
    fn cost(&self, a: &Assignment) -> Option<usize> {
        let (sense, of) = self.objective.as_ref()?;
        let on = self.count(a, of);
        Some(match sense {
            Sense::Minimize => on,
            Sense::Maximize => of.len() - on,
        })
    }
}

/// A value for every fact and a value index for every choice.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Assignment {
    facts: Vec<bool>,
    picks: Vec<usize>,
}

// ---- compiling to clauses ----

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Role {
    /// A choice takes a value.
    HasValue(usize),
    /// A choice takes no more than one value.
    OneValue(usize),
    Constraint(usize),
    /// The objective costs at most this much.
    Bound(usize),
    /// Rules out a solution already found.
    Block,
}

/// Clauses that hold or fail together: what a refutation names is a set of groups.
struct Group {
    role: Role,
    clauses: Vec<Vec<i32>>,
}

struct Compiled {
    vars: usize,
    facts: Vec<i32>,
    picks: Vec<Vec<i32>>,
    groups: Vec<Group>,
}

fn fresh(vars: &mut usize) -> i32 {
    *vars += 1;
    *vars as i32
}

impl Compiled {
    fn new(p: &Problem) -> Self {
        let mut vars = 0;
        let facts = (0..p.facts.len()).map(|_| fresh(&mut vars)).collect();
        let mut picks = vec![];
        for choice in &p.choices {
            picks.push((0..choice.values.len()).map(|_| fresh(&mut vars)).collect());
        }
        let mut c = Compiled {
            vars,
            facts,
            picks,
            groups: vec![],
        };
        for i in 0..p.choices.len() {
            let has = vec![c.picks[i].clone()];
            let mut one = vec![];
            at_most(&mut c.vars, &c.picks[i], 1, &mut one);
            c.groups.push(Group {
                role: Role::HasValue(i),
                clauses: has,
            });
            c.groups.push(Group {
                role: Role::OneValue(i),
                clauses: one,
            });
        }
        for (i, constraint) in p.constraints.iter().enumerate() {
            let mut vars = c.vars;
            let mut out = vec![];
            c.encode(p, &mut vars, &constraint.kind, &mut out);
            c.vars = vars;
            c.groups.push(Group {
                role: Role::Constraint(i),
                clauses: out,
            });
        }
        c
    }

    fn lit(&self, l: &Lit) -> i32 {
        let v = match l.atom {
            Atom::Fact(i) => self.facts[i],
            Atom::Pick(c, j) => self.picks[c][j],
        };
        if l.holds { v } else { -v }
    }

    fn lits(&self, of: &[Lit]) -> Vec<i32> {
        of.iter().map(|l| self.lit(l)).collect()
    }

    fn encode(&self, p: &Problem, vars: &mut usize, kind: &Kind, out: &mut Vec<Vec<i32>>) {
        match kind {
            Kind::Any(of) => out.push(self.lits(of)),
            Kind::All(of) => out.extend(self.lits(of).into_iter().map(|l| vec![l])),
            Kind::If { when, then, any } => {
                let unless: Vec<i32> = self.lits(when).into_iter().map(|l| -l).collect();
                if *any {
                    out.push([unless, self.lits(then)].concat());
                } else {
                    for t in self.lits(then) {
                        let mut clause = unless.clone();
                        clause.push(t);
                        out.push(clause);
                    }
                }
            }
            Kind::Count { min, max, of } => between(vars, &self.lits(of), *min, *max, out),
            Kind::AllDifferent(choices) => {
                let mut by_value: BTreeMap<&str, Vec<i32>> = BTreeMap::new();
                for &c in choices {
                    for (j, v) in p.choices[c].values.iter().enumerate() {
                        by_value.entry(v).or_default().push(self.picks[c][j]);
                    }
                }
                for lits in by_value.values() {
                    at_most(vars, lits, 1, out);
                }
            }
            Kind::Parity { odd, of } => parity(vars, &self.lits(of), *odd, out),
        }
    }
}

/// Between `min` and `max` of `lits` are true, each position counted.
fn between(vars: &mut usize, lits: &[i32], min: usize, max: usize, out: &mut Vec<Vec<i32>>) {
    let n = lits.len();
    if min > n {
        out.push(vec![]);
        return;
    }
    if min == 1 {
        out.push(lits.to_vec());
    } else if min > 1 {
        let negated: Vec<i32> = lits.iter().map(|l| -l).collect();
        at_most(vars, &negated, n - min, out);
    }
    at_most(vars, lits, max, out);
}

/// Literals of a sequential counter, estimated from above.
fn counter_weight(n: usize, k: usize) -> usize {
    n.saturating_mul(k).saturating_mul(5)
}

/// Literals of a sorting network over `n` inputs, estimated from above.
fn network_weight(n: usize) -> usize {
    let depth = n.next_power_of_two().trailing_zeros() as usize;
    // At most `n/2` comparators in each of `depth * (depth + 1) / 2` layers, seven literals each.
    n.saturating_mul(depth * (depth + 1) * 7) / 4 + n
}

fn at_most_weight(n: usize, k: usize) -> usize {
    if k >= n {
        0
    } else if k == 0 {
        n
    } else if k == 1 && n <= PAIRWISE {
        n * n
    } else {
        counter_weight(n, k).min(network_weight(n))
    }
}

/// Outputs `0..=last` of a sorting network over `lits`: output `j` is forced true once more
/// than `j` of them hold. Batcher's odd-even merge sort, without the comparators no output
/// asked for depends on; about `n * log²(n) / 4` comparators, whatever `last` is.
fn sorted(vars: &mut usize, lits: &[i32], last: usize, out: &mut Vec<Vec<i32>>) -> Vec<i32> {
    let n = lits.len();
    let size = n.next_power_of_two();
    let mut comparators = vec![];
    let mut p = 1;
    while p < size {
        let mut k = p;
        while k >= 1 {
            for j in (k % p..size - k).step_by(2 * k) {
                for i in j..(j + k).min(size - k) {
                    if i / (2 * p) == (i + k) / (2 * p) {
                        comparators.push((i, i + k));
                    }
                }
            }
            k /= 2;
        }
        p *= 2;
    }
    // Which outputs of each comparator matter, from the last one back.
    let mut needed: Vec<bool> = (0..size).map(|w| w <= last).collect();
    let mut wanted = vec![(false, false); comparators.len()];
    for (&(a, b), want) in comparators.iter().zip(&mut wanted).rev() {
        *want = (needed[a], needed[b]);
        let either = needed[a] || needed[b];
        (needed[a], needed[b]) = (either, either);
    }
    // A wire past the inputs is false, and stays so.
    let mut wire: Vec<Option<i32>> = lits.iter().copied().map(Some).collect();
    wire.resize(size, None);
    for (&(a, b), &(high, low)) in comparators.iter().zip(&wanted) {
        let (Some(x), Some(y)) = (wire[a], wire[b]) else {
            // The true ones go to `a`: the one input that is not constant, if any.
            (wire[a], wire[b]) = (wire[a].or(wire[b]), None);
            continue;
        };
        if high {
            let h = fresh(vars);
            out.push(vec![-x, h]);
            out.push(vec![-y, h]);
            wire[a] = Some(h);
        }
        if low {
            let l = fresh(vars);
            out.push(vec![-x, -y, l]);
            wire[b] = Some(l);
        }
    }
    wire.into_iter().take(last + 1).flatten().collect()
}

/// At most `k` of `lits` are true: pairwise for one of few, else a sequential counter, or a
/// sorting network where that is smaller.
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
    if network_weight(n) < counter_weight(n, k) {
        let outputs = sorted(vars, lits, k, out);
        out.push(vec![-outputs[k]]);
        return;
    }
    // s[i][j] is forced true once more than j of lits[..=i] hold.
    let mut s = vec![vec![0; k]; n - 1];
    for row in &mut s {
        for cell in row.iter_mut() {
            *cell = fresh(vars);
        }
    }
    out.push(vec![-lits[0], s[0][0]]);
    out.extend(s[0][1..].iter().map(|&c| vec![-c]));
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

/// An odd (or even) number of `lits` are true: a chain of three-variable exclusive-ors,
/// each written as its four clauses, the shape the Harnais's parity argument reads.
fn parity(vars: &mut usize, lits: &[i32], odd: bool, out: &mut Vec<Vec<i32>>) {
    let Some((&last, rest)) = lits.split_last() else {
        if odd {
            out.push(vec![]);
        }
        return;
    };
    let Some((&first, middle)) = rest.split_first() else {
        out.push(vec![if odd { last } else { -last }]);
        return;
    };
    let mut sum = first;
    for &l in middle {
        let t = fresh(vars);
        // t = sum ^ l: no odd number of true among sum, l, t.
        out.push(vec![-sum, l, t]);
        out.push(vec![sum, -l, t]);
        out.push(vec![sum, l, -t]);
        out.push(vec![-sum, -l, -t]);
        sum = t;
    }
    if odd {
        out.push(vec![sum, last]);
        out.push(vec![-sum, -last]);
    } else {
        out.push(vec![-sum, last]);
        out.push(vec![sum, -last]);
    }
}

fn by_size(vars: usize, clauses: usize) -> Branching {
    if vars <= LOOKAHEAD_VARS && clauses <= LOOKAHEAD_CLAUSES {
        Branching::Lookahead { width: 16 }
    } else {
        Branching::Activity
    }
}

// ---- searching ----

/// How a refutation was checked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Checker {
    /// By the Harnais's own checker, with the kind of certificate it accepted.
    Harnais(Rule),
    /// By replaying an addition-only RUP proof with plain unit propagation.
    Replay,
    /// By counting, on the request itself, the values open to choices that must all differ.
    Counted,
    /// By summing, on the request itself, parities over facts to `0 = 1`.
    Summed,
    /// A constraint that can never hold as written (it compiles to the empty clause).
    Evident,
}

/// What became of a claim that something cannot happen.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Settled {
    /// Proved, with the groups the proof needs. `smallest`: none of them can be dropped.
    Proved {
        checker: Checker,
        groups: Vec<Role>,
        smallest: bool,
    },
    /// The search refuted it, but the refutation could not be checked within the limits.
    Unchecked { groups: Vec<Role> },
    /// The limits were reached before the search concluded.
    Open,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Status {
    Solved,
    Impossible(Settled),
    Unknown,
}

/// What one call found. Every solution in it was checked against every constraint;
/// [`Answer::text`] says what else was proved, and how.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Answer {
    status: Status,
    solutions: Vec<Assignment>,
    /// Asked for more solutions than were found: whether there is no other.
    others: Option<Settled>,
    /// The objective: the best cost found, and whether better is ruled out.
    best: Option<(usize, Settled)>,
    conflicts: u64,
}

enum Found {
    Model(Assignment),
    Refuted(Vec<usize>),
    Unknown,
}

struct Engine<'p> {
    problem: &'p Problem,
    c: Compiled,
    /// The objective's sorted literals: output `j` is forced true once the cost passes `j`.
    /// One counter serves every bound of a call. Its clauses only define its own variables,
    /// so they need no selector; a proof writes the bound out anew ([`Engine::clauses_of`]).
    counter: Vec<Vec<i32>>,
    outputs: Vec<i32>,
    selectors: Vec<i32>,
    group_of: BTreeMap<i32, usize>,
    solver: Solver,
    branching: Branching,
    /// Small enough for lookahead: activity gets a first slice, lookahead the rest.
    small: bool,
    switched: bool,
    left: Budget,
    spent: u64,
}

impl<'p> Engine<'p> {
    fn new(problem: &'p Problem) -> Self {
        let mut c = Compiled::new(problem);
        let mut selectors = vec![];
        let mut group_of = BTreeMap::new();
        for g in 0..c.groups.len() {
            let s = fresh(&mut c.vars);
            selectors.push(s);
            group_of.insert(s, g);
        }
        let clauses = c.groups.iter().map(|g| g.clauses.len()).sum();
        let small = by_size(c.vars, clauses) != Branching::Activity;
        let mut engine = Engine {
            problem,
            c,
            counter: vec![],
            outputs: vec![],
            selectors,
            group_of,
            solver: Solver::new(Options::default()),
            branching: Branching::Activity,
            small,
            switched: false,
            left: BUDGET,
            spent: 0,
        };
        // A solver that refuses its clauses answers nothing: every search below is Unknown.
        if engine.load().is_err() {
            engine.left.conflicts = 0;
        }
        engine
    }

    /// A fresh solver holding every group, each behind its selector.
    fn load(&mut self) -> Result<(), cdcl_open::Error> {
        let mut s = Solver::new(Options {
            seed: self.problem.seed,
            proof_literals: 0,
            branching: self.branching,
        });
        s.reserve(self.c.vars)?;
        for (g, group) in self.c.groups.iter().enumerate() {
            for clause in &group.clauses {
                let mut guarded = clause.clone();
                guarded.push(-self.selectors[g]);
                s.add_clause(&guarded)?;
            }
        }
        for clause in &self.counter {
            s.add_clause(clause)?;
        }
        // The seed picks the value each fact and each choice tries first: another seed,
        // another solution wherever the constraints leave room.
        let mut state = self.problem.seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
        let mut next = || {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state
        };
        for &v in &self.c.facts {
            s.prefer(if next() & 1 == 1 { v } else { -v })?;
        }
        for picks in &self.c.picks {
            let chosen = (next() % picks.len() as u64) as usize;
            for (j, &v) in picks.iter().enumerate() {
                s.prefer(if j == chosen { v } else { -v })?;
            }
        }
        self.solver = s;
        Ok(())
    }

    fn add(&mut self, role: Role, clauses: Vec<Vec<i32>>) -> Result<usize, cdcl_open::Error> {
        let g = self.c.groups.len();
        let s = fresh(&mut self.c.vars);
        self.solver.reserve(self.c.vars)?;
        for clause in &clauses {
            let mut guarded = clause.clone();
            guarded.push(-s);
            self.solver.add_clause(&guarded)?;
        }
        self.c.groups.push(Group { role, clauses });
        self.selectors.push(s);
        self.group_of.insert(s, g);
        Ok(g)
    }

    fn charge(&mut self, m: &Metrics) {
        let l = &mut self.left;
        l.conflicts = l.conflicts.saturating_sub(m.conflicts);
        l.decisions = l.decisions.saturating_sub(m.decisions);
        l.propagations = l.propagations.saturating_sub(m.propagations);
        l.steps = l.steps.saturating_sub(m.steps);
        self.spent += m.conflicts;
    }

    fn exhausted(&self) -> bool {
        let l = &self.left;
        l.conflicts == 0 || l.decisions == 0 || l.propagations == 0 || l.steps == 0
    }

    /// Room left for at least a quarter of the work of a call: what proofs are kept for.
    fn roomy(&self) -> bool {
        let (l, b) = (&self.left, &BUDGET);
        l.conflicts > b.conflicts / 4
            && l.decisions > b.decisions / 4
            && l.propagations > b.propagations / 4
            && l.steps > b.steps / 4
    }

    fn search(&mut self, active: &[usize]) -> Result<Found, cdcl_open::Error> {
        loop {
            if self.exhausted() {
                return Ok(Found::Unknown);
            }
            let assumptions: Vec<i32> = active.iter().map(|&g| self.selectors[g]).collect();
            let mut budget = self.left;
            if self.small && !self.switched {
                budget.conflicts = budget.conflicts.min(FIRST_SLICE);
            }
            let attempt = self.solver.solve(&assumptions, budget)?;
            self.charge(&attempt.metrics);
            match attempt.witness {
                Witness::Model(bits) => return Ok(Found::Model(self.read(&bits))),
                Witness::Refuted { core, .. } => {
                    let mut groups: Vec<usize> = core
                        .iter()
                        .filter_map(|s| self.group_of.get(s).copied())
                        .collect();
                    groups.sort_unstable();
                    groups.dedup();
                    // Every clause is behind a selector: only assumptions can be refuted.
                    if groups.is_empty() {
                        return Ok(Found::Unknown);
                    }
                    return Ok(Found::Refuted(groups));
                }
                // The other rule once, with what is left: lookahead and activity each solve
                // quickly what the other may not.
                Witness::Unknown
                    if !self.switched && (self.small || self.c.vars <= 4 * LOOKAHEAD_VARS) =>
                {
                    self.switched = true;
                    self.branching = match self.branching {
                        Branching::Activity => Branching::Lookahead { width: 16 },
                        _ => Branching::Activity,
                    };
                    self.load()?;
                }
                Witness::Unknown => return Ok(Found::Unknown),
            }
        }
    }

    fn read(&self, bits: &[bool]) -> Assignment {
        let on = |v: i32| bits.get(v as usize - 1).copied().unwrap_or(false);
        Assignment {
            facts: self.c.facts.iter().map(|&v| on(v)).collect(),
            picks: self
                .c
                .picks
                .iter()
                .map(|vs| vs.iter().position(|&v| on(v)).unwrap_or(usize::MAX))
                .collect(),
        }
    }

    /// Drop from a refuted set every group it does not need, while room is left for the
    /// proof. Choices' "one value only" go first: a matching argument does without them.
    fn shrink(&mut self, mut set: Vec<usize>) -> Result<(Vec<usize>, bool), cdcl_open::Error> {
        let mut order = set.clone();
        order.sort_by_key(|&g| {
            let one = matches!(self.c.groups[g].role, Role::OneValue(_));
            (!one, std::cmp::Reverse(g))
        });
        let mut smallest = true;
        for g in order {
            if !set.contains(&g) {
                continue;
            }
            if !self.roomy() {
                smallest = false;
                break;
            }
            let trial: Vec<usize> = set.iter().copied().filter(|&h| h != g).collect();
            match self.search(&trial)? {
                Found::Refuted(core) => set = core,
                Found::Model(_) => {}
                Found::Unknown => smallest = false,
            }
        }
        Ok((set, smallest))
    }

    /// The clauses of some groups, their variables numbered from 1 in order of appearance.
    fn clauses_of(&self, set: &[usize]) -> Cnf {
        let mut number: BTreeMap<u32, i32> = BTreeMap::new();
        let mut clauses = vec![];
        let mut vars = self.c.vars;
        for &g in set {
            let mut written = vec![];
            let group = match self.c.groups[g].role {
                Role::Bound(cost) => {
                    let lits = self.objective().unwrap_or_default();
                    at_most(&mut vars, &lits, cost, &mut written);
                    &written
                }
                _ => &self.c.groups[g].clauses,
            };
            for clause in group {
                let mut renamed = Vec::with_capacity(clause.len());
                for &l in clause {
                    let next = number.len() as i32 + 1;
                    let v = *number.entry(l.unsigned_abs()).or_insert(next);
                    renamed.push(if l > 0 { v } else { -v });
                }
                clauses.push(renamed);
            }
        }
        Cnf {
            vars: number.len(),
            clauses,
        }
    }

    /// The Harnais's verdict on some groups, from the route with a conflict budget; nothing
    /// outside its bounds.
    fn route(&mut self, set: &[usize], conflicts: u64) -> Option<(Checked, Option<Rule>)> {
        let cnf = self.clauses_of(set);
        if cnf.vars > HARNAIS_VARS
            || cnf.clauses.len() > HARNAIS_CLAUSES
            || cnf.clauses.iter().any(Vec::is_empty)
            || self.exhausted()
        {
            return None;
        }
        let solved = route::solve_verified(&cnf, conflicts.min(self.left.conflicts) as u32);
        self.charge(&solved.metrics);
        Some((solved.verdict, solved.rule))
    }

    /// The lab's specialists before any search. Choices that must all differ and have too
    /// few values between them (a Hall violation), or parity constraints that sum to
    /// `0 = 1`, are proved contradictory at once, where a search may need exponentially many
    /// conflicts. Each candidate is then shrunk with the same route as its judge.
    fn probe(&mut self) -> Option<Settled> {
        self.probe_clauses().or_else(|| self.probe_request())
    }

    /// The same two arguments on the request, for what the Harnais's bounds leave out.
    fn probe_request(&mut self) -> Option<Settled> {
        // The search keeps most of the work, whatever these cost.
        let share = self.left.steps / 8;
        let mut fuel = share;
        let mut found = None;
        for (i, c) in self.problem.constraints.iter().enumerate() {
            let Kind::AllDifferent(choices) = &c.kind else {
                continue;
            };
            if let Some(set) = self.problem.crowded(choices, &mut fuel) {
                let mut groups: Vec<Role> = set.into_iter().map(Role::HasValue).collect();
                groups.push(Role::Constraint(i));
                found = Some((Checker::Counted, groups, true));
                break;
            }
        }
        if found.is_none() {
            found = self.problem.odd_ones(&mut fuel).map(|(set, smallest)| {
                let groups = set.into_iter().map(Role::Constraint).collect();
                (Checker::Summed, groups, smallest)
            });
        }
        self.left.steps -= share - fuel;
        let (mut checker, groups, smallest) = found?;
        let set: Vec<usize> = (0..self.c.groups.len())
            .filter(|&g| groups.contains(&self.c.groups[g].role))
            .collect();
        if let Some((Checked::Unsatisfiable, Some(rule))) = self.route(&set, 1) {
            checker = Checker::Harnais(rule);
        }
        Some(Settled::Proved {
            checker,
            groups,
            smallest,
        })
    }

    fn probe_clauses(&mut self) -> Option<Settled> {
        let at = |role: Role, groups: &[Group]| groups.iter().position(|g| g.role == role);
        let mut candidates: Vec<Vec<usize>> = vec![];
        for (i, c) in self.problem.constraints.iter().enumerate() {
            if let Kind::AllDifferent(choices) = &c.kind {
                let mut set: Vec<usize> = choices
                    .iter()
                    .filter_map(|&ch| at(Role::HasValue(ch), &self.c.groups))
                    .collect();
                set.sort_unstable();
                set.dedup();
                set.extend(at(Role::Constraint(i), &self.c.groups));
                candidates.push(set);
            }
        }
        // Parity constraints, with the facts set outright: facts are parities over one.
        let parity: Vec<usize> = (0..self.c.groups.len())
            .filter(|&g| match self.c.groups[g].role {
                Role::Constraint(i) => match &self.problem.constraints[i].kind {
                    Kind::Parity { .. } | Kind::All(_) => true,
                    Kind::Any(of) => of.len() == 1,
                    _ => false,
                },
                _ => false,
            })
            .collect();
        let parities = parity.iter().any(|&g| match self.c.groups[g].role {
            Role::Constraint(i) => matches!(self.problem.constraints[i].kind, Kind::Parity { .. }),
            _ => false,
        });
        if parities {
            candidates.push(parity);
        }
        for mut set in candidates {
            let Some((Checked::Unsatisfiable, Some(mut rule))) = self.route(&set, 1) else {
                continue;
            };
            let mut smallest = true;
            for g in set.clone() {
                let trial: Vec<usize> = set.iter().copied().filter(|&h| h != g).collect();
                match self.route(&trial, 1_000) {
                    Some((Checked::Unsatisfiable, Some(r))) => {
                        set = trial;
                        rule = r;
                    }
                    Some((Checked::Satisfiable, _)) => {}
                    _ => smallest = false,
                }
            }
            return Some(Settled::Proved {
                checker: Checker::Harnais(rule),
                groups: set.iter().map(|&g| self.c.groups[g].role).collect(),
                smallest,
            });
        }
        None
    }

    /// Check that the groups' clauses alone have no model, by a checker that shares no code
    /// with the search.
    fn certify(&mut self, set: &[usize]) -> Result<Option<Checker>, cdcl_open::Error> {
        let Cnf { vars, clauses } = self.clauses_of(set);
        if clauses.iter().any(Vec::is_empty) {
            return Ok(Some(Checker::Evident));
        }
        if vars <= HARNAIS_VARS && clauses.len() <= HARNAIS_CLAUSES && !self.exhausted() {
            let conflicts = self.left.conflicts.min(100_000) as u32;
            let cnf = Cnf {
                vars,
                clauses: clauses.clone(),
            };
            let solved = route::solve_verified(&cnf, conflicts);
            self.charge(&solved.metrics);
            match (solved.verdict, solved.rule) {
                (Checked::Unsatisfiable, Some(rule)) => return Ok(Some(Checker::Harnais(rule))),
                // The groups were refuted by the search: a model here would be a fault, and
                // nothing is claimed.
                (Checked::Satisfiable, _) => return Ok(None),
                _ => {}
            }
        }
        if self.exhausted() {
            return Ok(None);
        }
        let options = Options {
            seed: 0,
            proof_literals: PROOF_LITERALS,
            branching: by_size(vars, clauses.len()),
        };
        let attempt = cdcl_open::solve(vars, &clauses, self.left, options)?;
        self.charge(&attempt.metrics);
        let Witness::Refuted {
            lemmas: Some(lemmas),
            ..
        } = attempt.witness
        else {
            return Ok(None);
        };
        // A check of the replay costs about what a step of the search does.
        let steps = &mut self.left.steps;
        let replayed = cdcl_open::rup_replay(vars, &clauses, &[], &lemmas, steps);
        Ok((replayed == Some(true)).then_some(Checker::Replay))
    }

    fn settle(&mut self, core: Vec<usize>) -> Result<Settled, cdcl_open::Error> {
        // The proof first: what is left then goes to naming fewer constraints, never the
        // other way round.
        let first = self.certify(&core)?;
        let (mut set, mut smallest) = self.shrink(core.clone())?;
        let mut proof = match first {
            Some(_) if set.len() == core.len() => first,
            _ => self.certify(&set)?,
        };
        if proof.is_none() && first.is_some() {
            (set, smallest, proof) = (core, false, first);
        }
        let groups = set.iter().map(|&g| self.c.groups[g].role).collect();
        Ok(match proof {
            Some(checker) => Settled::Proved {
                checker,
                groups,
                smallest,
            },
            None => Settled::Unchecked { groups },
        })
    }

    /// A model the constraints as written accept, or nothing: never a solution on the
    /// search's word.
    fn checked(&self, a: Assignment) -> Option<Assignment> {
        self.problem.satisfied(&a).then_some(a)
    }

    fn objective(&self) -> Option<Vec<i32>> {
        let (sense, of) = self.problem.objective.as_ref()?;
        let lits = self.c.lits(of);
        Some(match sense {
            Sense::Minimize => lits,
            Sense::Maximize => lits.into_iter().map(|l| -l).collect(),
        })
    }

    /// The objective costs at most `cost`. The first bound asked for is the loosest.
    fn bound(&mut self, cost: usize, lits: &[i32]) -> Result<usize, cdcl_open::Error> {
        if cost >= lits.len() {
            return self.add(Role::Bound(cost), vec![]);
        }
        if self.outputs.len() <= cost {
            let mut clauses = vec![];
            self.outputs = sorted(&mut self.c.vars, lits, cost, &mut clauses);
            self.solver.reserve(self.c.vars)?;
            for clause in &clauses {
                self.solver.add_clause(clause)?;
            }
            self.counter.extend(clauses);
        }
        // The search left the last solution's values as its first choices: from there it would
        // give up one literal per bound. Start from the cheap value of each instead.
        for &l in lits {
            self.solver.prefer(-l)?;
        }
        self.add(Role::Bound(cost), vec![vec![-self.outputs[cost]]])
    }

    fn blocking(&self, a: &Assignment) -> Vec<i32> {
        let facts = self
            .c
            .facts
            .iter()
            .zip(&a.facts)
            .map(|(&v, &on)| if on { -v } else { v });
        let picks = self.c.picks.iter().zip(&a.picks).map(|(vs, &j)| -vs[j]);
        facts.chain(picks).collect()
    }

    fn answer(&mut self) -> Result<Answer, cdcl_open::Error> {
        let mut answer = Answer::unknown(0);
        if let Some(proved) = self.probe() {
            answer.status = Status::Impossible(proved);
            answer.conflicts = self.spent;
            return Ok(answer);
        }
        let mut active: Vec<usize> = (0..self.c.groups.len()).collect();
        let mut best = match self.search(&active)? {
            Found::Unknown => return Ok(Answer::unknown(self.spent)),
            Found::Refuted(core) => {
                answer.status = Status::Impossible(self.settle(core)?);
                answer.conflicts = self.spent;
                return Ok(answer);
            }
            Found::Model(a) => match self.checked(a) {
                Some(a) => a,
                None => return Ok(Answer::unknown(self.spent)),
            },
        };
        if let Some(lits) = self.objective() {
            loop {
                let cost = self.problem.cost(&best).unwrap_or(0);
                if cost == 0 {
                    let least = Settled::Proved {
                        checker: Checker::Evident,
                        groups: vec![],
                        smallest: true,
                    };
                    answer.best = Some((0, least));
                    break;
                }
                let g = self.bound(cost - 1, &lits)?;
                let trial: Vec<usize> = active.iter().copied().chain([g]).collect();
                match self.search(&trial)? {
                    Found::Model(a) => match self.checked(a) {
                        Some(a) => best = a,
                        None => return Ok(Answer::unknown(self.spent)),
                    },
                    Found::Refuted(core) => {
                        answer.best = Some((cost, self.settle(core)?));
                        break;
                    }
                    Found::Unknown => {
                        answer.best = Some((cost, Settled::Open));
                        break;
                    }
                }
            }
            // Further solutions are as good as the best one found.
            let cost = self.problem.cost(&best).unwrap_or(0);
            let g = self.bound(cost, &lits)?;
            active.push(g);
        }
        answer.status = Status::Solved;
        answer.solutions.push(best);
        while answer.solutions.len() < self.problem.solutions {
            let last = answer.solutions.last().map(|a| self.blocking(a));
            let g = self.add(Role::Block, last.into_iter().collect())?;
            active.push(g);
            match self.search(&active)? {
                Found::Model(a) => match self.checked(a) {
                    Some(a) => answer.solutions.push(a),
                    None => break,
                },
                Found::Refuted(core) => {
                    answer.others = Some(self.settle(core)?);
                    break;
                }
                Found::Unknown => {
                    answer.others = Some(Settled::Open);
                    break;
                }
            }
        }
        answer.conflicts = self.spent;
        Ok(answer)
    }
}

// ---- the answer, in words and in data ----

fn checker_words(c: Checker) -> &'static str {
    match c {
        Checker::Harnais(Rule::Matching) => "Hall violation checked by the Harnais",
        Checker::Harnais(Rule::Parity) => "parity argument checked by the Harnais",
        Checker::Harnais(Rule::Search) => "RUP proof checked by the Harnais",
        Checker::Replay => "RUP proof replayed by an independent checker",
        Checker::Counted => "Hall violation counted on the request",
        Checker::Summed => "parity argument summed on the request",
        Checker::Evident => "a constraint that cannot hold as written",
    }
}

fn checker_key(c: Checker) -> &'static str {
    match c {
        Checker::Harnais(Rule::Matching) => "harnais:hall",
        Checker::Harnais(Rule::Parity) => "harnais:parity",
        Checker::Harnais(Rule::Search) => "harnais:rup",
        Checker::Replay => "rup-replay",
        Checker::Counted => "hall-count",
        Checker::Summed => "parity-sum",
        Checker::Evident => "evident",
    }
}

impl Answer {
    fn unknown(conflicts: u64) -> Self {
        Answer {
            status: Status::Unknown,
            solutions: vec![],
            others: None,
            best: None,
            conflicts,
        }
    }

    /// Whether a solution was found (and checked).
    pub fn solved(&self) -> bool {
        self.status == Status::Solved
    }

    /// Whether the constraints were proved contradictory.
    pub fn impossible(&self) -> bool {
        matches!(self.status, Status::Impossible(Settled::Proved { .. }))
    }

    /// How many solutions were found, each checked against every constraint.
    pub fn solutions(&self) -> usize {
        self.solutions.len()
    }

    /// The cost beyond which nothing is said about other solutions: they were only looked for
    /// among those as good as the best found. `None` when what was said holds at any cost:
    /// without an objective, or with a refutation that never used the bound.
    fn within(&self) -> Option<usize> {
        let (cost, _) = self.best.as_ref()?;
        match &self.others {
            Some(Settled::Proved { groups, .. } | Settled::Unchecked { groups })
                if !groups.iter().any(|g| matches!(g, Role::Bound(_))) =>
            {
                None
            }
            _ => Some(*cost),
        }
    }

    /// The constraints named by the proof of impossibility, or of "no other solution" or
    /// "nothing better": their names, then the choices they need, each once.
    fn involved(p: &Problem, groups: &[Role]) -> (Vec<String>, Vec<String>) {
        let mut rules = vec![];
        let mut choices = BTreeSet::new();
        for role in groups {
            match *role {
                Role::Constraint(i) => {
                    let c = &p.constraints[i];
                    rules.push(if c.named {
                        format!("\"{}\"", c.name)
                    } else {
                        c.name.clone()
                    });
                }
                Role::HasValue(c) | Role::OneValue(c) => {
                    choices.insert(p.choices[c].name.clone());
                }
                Role::Bound(_) | Role::Block => {}
            }
        }
        (rules, choices.into_iter().collect())
    }

    fn involved_text(p: &Problem, groups: &[Role]) -> String {
        let (rules, choices) = Self::involved(p, groups);
        let mut parts = rules;
        if !choices.is_empty() {
            parts.push(format!("the choices {}", choices.join(", ")));
        }
        parts.join(", ")
    }

    fn solution_text(p: &Problem, a: &Assignment) -> String {
        let mut lines = vec![];
        let picks: Vec<String> = p
            .choices
            .iter()
            .zip(&a.picks)
            .map(|(c, &j)| format!("{} = {}", c.name, c.values[j]))
            .collect();
        if !picks.is_empty() {
            lines.push(picks.join("; "));
        }
        let on: Vec<&str> = p
            .facts
            .iter()
            .zip(&a.facts)
            .filter(|(_, v)| **v)
            .map(|(n, _)| n.as_str())
            .collect();
        let off: Vec<&str> = p
            .facts
            .iter()
            .zip(&a.facts)
            .filter(|(_, v)| !**v)
            .map(|(n, _)| n.as_str())
            .collect();
        if !p.facts.is_empty() {
            lines.push(format!(
                "true: {}",
                if on.is_empty() {
                    "none".into()
                } else {
                    on.join(", ")
                }
            ));
            if p.facts.len() <= 40 {
                lines.push(format!(
                    "false: {}",
                    if off.is_empty() {
                        "none".into()
                    } else {
                        off.join(", ")
                    }
                ));
            } else {
                lines.push("false: every other fact".into());
            }
        }
        lines.join("\n")
    }

    /// The answer as the model reads it.
    pub fn text(&self, p: &Problem) -> String {
        let mut out = vec![];
        match &self.status {
            Status::Unknown => {
                return format!(
                    "UNKNOWN: neither a solution nor a proof within this call's limits \
                     ({} conflicts searched). Make the problem smaller (fewer facts or values) \
                     or split it.",
                    self.conflicts
                );
            }
            Status::Impossible(Settled::Proved {
                checker,
                groups,
                smallest,
            }) => {
                out.push(format!(
                    "IMPOSSIBLE, proved ({}): these cannot all hold together:",
                    checker_words(*checker)
                ));
                let (rules, choices) = Self::involved(p, groups);
                out.extend(rules.into_iter().map(|r| format!("- {r}")));
                if !choices.is_empty() {
                    out.push(format!(
                        "- the choices {} (each takes exactly one value)",
                        choices.join(", ")
                    ));
                }
                out.push(if *smallest {
                    "None of these can be dropped: change or remove one of them.".into()
                } else {
                    "This set may not be the smallest.".into()
                });
                return out.join("\n");
            }
            Status::Impossible(Settled::Unchecked { groups }) => {
                return format!(
                    "NO SOLUTION FOUND: the search refuted {}, but its refutation could not be \
                     checked within this call's limits. Do not take it as proved.",
                    Self::involved_text(p, groups)
                );
            }
            Status::Impossible(Settled::Open) => {
                return "UNKNOWN: no solution found within this call's limits.".into();
            }
            Status::Solved => {}
        }
        let n = self.solutions.len();
        out.push(if n == 1 {
            "SOLUTION, checked against every constraint:".to_string()
        } else {
            format!("{n} SOLUTIONS, each checked against every constraint:")
        });
        let mut listed = 0;
        for (i, a) in self.solutions.iter().enumerate() {
            let text = Self::solution_text(p, a);
            if listed + text.len() > TEXT_SOLUTIONS {
                out.push(format!("… {} more in the structured result", n - i));
                break;
            }
            listed += text.len();
            out.push(if n == 1 {
                text
            } else {
                format!("#{}\n{text}", i + 1)
            });
        }
        if let (Some((cost, settled)), Some((sense, of))) = (&self.best, &p.objective) {
            let (word, shown) = match sense {
                Sense::Minimize => (
                    "LEAST",
                    format!("{cost} of the {} minimized true", of.len()),
                ),
                Sense::Maximize => (
                    "MOST",
                    format!("{} of the {} maximized true", of.len() - cost, of.len()),
                ),
            };
            out.push(match settled {
                Settled::Proved { groups, .. } if groups.is_empty() => {
                    format!("{word}: {shown}, the best possible.")
                }
                Settled::Proved {
                    checker, groups, ..
                } => format!(
                    "{word}: {shown}, proved best ({}); what rules out better: {}.",
                    checker_words(*checker),
                    Self::involved_text(p, groups)
                ),
                Settled::Unchecked { .. } => format!(
                    "{word} FOUND: {shown}; better was refuted by the search but not checked."
                ),
                Settled::Open => format!(
                    "{word} FOUND: {shown}; whether better exists is open within this call's limits."
                ),
            });
        }
        let as_good = match (&self.others, self.within()) {
            (Some(_), Some(_)) => " AS GOOD",
            _ => "",
        };
        match &self.others {
            Some(Settled::Proved { checker, .. }) => out.push(format!(
                "NO OTHER SOLUTION{as_good}, proved ({}).{}",
                checker_words(*checker),
                if as_good.is_empty() {
                    ""
                } else {
                    " Others may exist at a worse objective."
                }
            )),
            Some(Settled::Unchecked { .. }) => out.push(format!(
                "No other solution{} was found; the search refuted one but could not check it.",
                as_good.to_lowercase()
            )),
            Some(Settled::Open) => out.push(format!(
                "Whether other solutions{} exist is open within this call's limits.",
                as_good.to_lowercase()
            )),
            None => {}
        }
        out.join("\n")
    }

    fn settled_json(p: &Problem, s: &Settled) -> Value {
        match s {
            Settled::Proved {
                checker,
                groups,
                smallest,
            } => {
                let (rules, choices) = Self::involved(p, groups);
                json!({"proved": true, "by": checker_key(*checker), "constraints": rules,
                       "choices": choices, "smallest": smallest})
            }
            Settled::Unchecked { groups } => {
                let (rules, choices) = Self::involved(p, groups);
                json!({"proved": false, "refuted_unchecked": true, "constraints": rules, "choices": choices})
            }
            Settled::Open => json!({"proved": false}),
        }
    }

    /// The answer as data, for a host.
    pub fn json(&self, p: &Problem) -> Value {
        let solutions: Vec<Value> = self
            .solutions
            .iter()
            .map(|a| {
                let choices: serde_json::Map<String, Value> = p
                    .choices
                    .iter()
                    .zip(&a.picks)
                    .map(|(c, &j)| (c.name.clone(), Value::from(c.values[j].clone())))
                    .collect();
                let on: Vec<&str> = p
                    .facts
                    .iter()
                    .zip(&a.facts)
                    .filter(|(_, v)| **v)
                    .map(|(n, _)| n.as_str())
                    .collect();
                let off: Vec<&str> = p
                    .facts
                    .iter()
                    .zip(&a.facts)
                    .filter(|(_, v)| !**v)
                    .map(|(n, _)| n.as_str())
                    .collect();
                json!({"choices": choices, "true": on, "false": off, "cost": p.cost(a)})
            })
            .collect();
        let status = match self.status {
            Status::Solved => "solved",
            Status::Impossible(Settled::Proved { .. }) => "impossible",
            Status::Impossible(_) | Status::Unknown => "unknown",
        };
        let mut v = json!({"status": status, "solutions": solutions, "conflicts": self.conflicts});
        if let Status::Impossible(s) = &self.status {
            v["conflicting"] = Self::settled_json(p, s);
        }
        if let Some(s) = &self.others {
            v["no_other"] = Self::settled_json(p, s);
            if let Some(cost) = self.within() {
                v["no_other"]["cost_at_most"] = json!(cost);
            }
        }
        if let Some((cost, s)) = &self.best {
            v["best"] = json!({"cost": cost, "proof": Self::settled_json(p, s)});
        }
        v
    }
}

// ---- the tool ----

/// Read the arguments of a `solve_constraints` call and answer them.
pub fn run(arguments: &Value) -> Outcome {
    match Problem::parse(arguments) {
        Err(e) => Outcome::invalid_arguments(format!("{TOOL}: {e}"), "invalid constraints"),
        Ok(problem) => {
            let answer = problem.solve();
            Outcome::ok(answer.text(&problem)).with_structured(answer.json(&problem))
        }
    }
}

fn literals_schema(description: &str) -> Value {
    json!({"type": "array", "items": {"type": "string"}, "description": description})
}

/// The tool, for a host that lists its own specs.
pub fn spec() -> ToolSpec {
    let count = json!({"type": "integer", "minimum": 0});
    ToolSpec {
        name: TOOL.into(),
        description: "Solve a constraint problem exactly instead of reasoning it out. Facts are \
            names that are true or false; choices take exactly one of their listed values. A \
            literal is \"fact\", \"!fact\" (false), \"choice=value\" or \"!choice=value\". \
            Constraints, each with a short name: any (at least one holds), all, if with then \
            (all hold) or then_any (one holds), at_most / at_least / exactly with of, \
            all_different (choice names), odd / even (parity). Every solution returned is \
            checked against every constraint. Impossible comes with a checked proof and the \
            constraints in conflict, none of which can be dropped. \"solutions\": 2 tells \
            whether a solution is the only one (a puzzle with one answer); \"minimize\" or \
            \"maximize\" finds the proved best, and further solutions are then only as good; \"seed\" gives another solution. Use it to place \
            or assign things under rules, to check that rules do not contradict, to build a \
            puzzle with exactly one answer."
            .into(),
        parameters: json!({
            "type": "object",
            "additionalProperties": false,
            "properties": {
                "choices": {
                    "type": "array",
                    "description": "Each choice takes exactly one of its values.",
                    "items": {
                        "type": "object",
                        "additionalProperties": false,
                        "required": ["name", "values"],
                        "properties": {
                            "name": {"type": "string"},
                            "values": {"type": "array", "items": {"type": "string"}}
                        }
                    }
                },
                "constraints": {
                    "type": "array",
                    "items": {
                        "type": "object",
                        "additionalProperties": false,
                        "properties": {
                            "name": {"type": "string"},
                            "any": literals_schema("at least one holds"),
                            "all": literals_schema("all hold"),
                            "if": literals_schema("when all of these hold…"),
                            "then": literals_schema("…all of these hold"),
                            "then_any": literals_schema("…at least one of these holds"),
                            "at_most": count.clone(),
                            "at_least": count.clone(),
                            "exactly": count,
                            "of": literals_schema("the literals at_most / at_least / exactly count"),
                            "all_different": literals_schema("choice names that take pairwise different values"),
                            "odd": literals_schema("an odd number of these hold"),
                            "even": literals_schema("an even number of these hold")
                        }
                    }
                },
                "minimize": literals_schema("as few of these true as possible"),
                "maximize": literals_schema("as many of these true as possible"),
                "solutions": {"type": "integer", "minimum": 1, "maximum": MAX_SOLUTIONS},
                "seed": {"type": "integer", "minimum": 0}
            }
        }),
        parallel_safe: false,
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
