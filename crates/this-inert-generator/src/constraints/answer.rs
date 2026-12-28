//! The answer, in words and in data.
use super::*;
use std::borrow::Cow;

fn quoted(s: &str) -> String {
    serde_json::to_string(s)
        .expect("a string is JSON-serializable")
        .replace('\u{2028}', "\\u2028")
        .replace('\u{2029}', "\\u2029")
}

// Keep ordinary names compact. Reserve bare integers for numbers and bare
// "none" for an empty list. Delimiters in names must not create new entries.
fn label(s: &str) -> Cow<'_, str> {
    if s != "none"
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.'))
        && s.parse::<i64>().is_err()
    {
        Cow::Borrowed(s)
    } else {
        Cow::Owned(quoted(s))
    }
}

fn choice_names(names: &[&str]) -> String {
    some_of(&names.iter().map(|s| label(s)).collect::<Vec<_>>())
}

/// How a refutation was checked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Checker {
    /// By the Harnais's own checker, with the kind of certificate it accepted.
    Harnais(Rule),
    /// By replaying an addition-only RUP proof with plain unit propagation.
    Replay,
    /// By replaying a RUP proof that also uses clauses drawn from sums and maps, each checked
    /// against the sum or the map it comes from.
    Derived,
    /// By counting, on the request itself, the values open to choices that must all differ.
    Counted,
    /// By summing, on the request itself, parities over facts to `0 = 1`.
    Summed,
    /// By adding up, on the request itself, whole multiples of its constraints.
    Added,
    /// A constraint that can never hold as written (it compiles to the empty clause).
    Evident,
}

/// What became of a claim that something cannot happen.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Settled {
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
pub(super) enum Status {
    Solved,
    Impossible(Settled),
    Unknown,
}

/// Counts of assignments of the original facts, choices and numbers.
/// Two solutions that look alike under `show` or `draw` can still be distinct.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SolutionCounts {
    /// Number returned, including when the listing stopped at its limit.
    pub listed: usize,
    /// Exact number of feasible assignments, or `None` if unproved.
    pub total: Option<usize>,
    /// Exact number attaining a proved optimum. Absent without such an
    /// optimum or when other optimal assignments may exist.
    pub optimal: Option<usize>,
}

/// What one call found. Every solution in it was checked against every constraint;
/// [`Answer::text`] says what else was proved, and how.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Answer {
    // Equality still compares answer contents. Rendering additionally
    // requires the same source allocation, never just equal role indices.
    source: Arc<()>,
    pub(super) status: Status,
    pub(super) solutions: Vec<Assignment>,
    /// Asked for more solutions than were found: whether there is no other.
    pub(super) others: Option<Settled>,
    /// The objective: the best cost found, and whether better is ruled out.
    pub(super) best: Option<(i64, Settled)>,
    /// A cost below which there is nothing, when the best is not settled.
    pub(super) floor: Option<i64>,
    pub(super) conflicts: u64,
}

pub(super) fn checker_words(c: Checker) -> &'static str {
    match c {
        Checker::Harnais(Rule::Matching) => "Hall violation checked by the Harnais",
        Checker::Harnais(Rule::Parity) => "parity argument checked by the Harnais",
        Checker::Harnais(Rule::Search) => "RUP proof checked by the Harnais",
        Checker::Replay => "RUP proof replayed by an independent checker",
        Checker::Derived => "proof replayed by an independent checker, sums and maps included",
        Checker::Counted => "Hall violation counted on the request",
        Checker::Summed => "parity argument summed on the request",
        Checker::Added => "constraints added up on the request",
        Checker::Evident => "a constraint that cannot hold as written",
    }
}

pub(super) fn checker_key(c: Checker) -> &'static str {
    match c {
        Checker::Harnais(Rule::Matching) => "harnais:hall",
        Checker::Harnais(Rule::Parity) => "harnais:parity",
        Checker::Harnais(Rule::Search) => "harnais:rup",
        Checker::Replay => "rup-replay",
        Checker::Derived => "derived-replay",
        Checker::Counted => "hall-count",
        Checker::Summed => "parity-sum",
        Checker::Added => "linear-sum",
        Checker::Evident => "evident",
    }
}

impl Answer {
    pub(super) fn unknown(problem: &Problem, conflicts: u64) -> Self {
        Answer {
            source: Arc::clone(&problem.source),
            status: Status::Unknown,
            solutions: vec![],
            others: None,
            best: None,
            floor: None,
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

    /// Interpret the existing certificates without starting another search.
    /// The original problem or a clone is required. A separate parse returns
    /// `None`, just as [`Self::json`] refuses to project an unrelated answer.
    ///
    /// An exclusion at the incumbent cost can establish the number of optima
    /// while leaving the total unknown. With `differ > 1` the exclusion rules
    /// out only sufficiently distant alternatives, even at the best cost.
    pub fn counts(&self, p: &Problem) -> Option<SolutionCounts> {
        if !Arc::ptr_eq(&self.source, &p.source) {
            return None;
        }
        let listed = self.solutions();
        let mut counts = SolutionCounts {
            listed,
            total: self.impossible().then_some(0),
            optimal: None,
        };
        if !self.solved()
            || listed == 0
            || listed >= p.solutions
            || p.differ != 1
            || !matches!(self.others, Some(Settled::Proved { .. }))
        {
            return Some(counts);
        }
        // The listing is capped at MAX_SOLUTIONS. Compare the original
        // assignments, independently of auxiliary variables and display filters.
        if self
            .solutions
            .iter()
            .enumerate()
            .any(|(i, a)| self.solutions[..i].contains(a))
        {
            return Some(counts);
        }
        if self.within().is_none() {
            counts.total = Some(listed);
        }
        if let Some((cost, Settled::Proved { .. })) = &self.best {
            counts.optimal = self
                .solutions
                .iter()
                .all(|a| p.cost(a) == Some(*cost))
                .then_some(listed);
        }
        Some(counts)
    }

    /// The cost beyond which nothing is said about other solutions: they were only looked for
    /// among those as good as the best found. `None` when what was said holds at any cost:
    /// without an objective, or with a refutation that never used the bound.
    pub(super) fn within(&self) -> Option<i64> {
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

    /// Both views list each choice once, in name order. Text groups rules
    /// separately and does not need the per-instance JSON labels.
    fn involved_choices<'a>(p: &'a Problem, groups: &[Role]) -> Vec<&'a str> {
        let mut choices = BTreeSet::new();
        for role in groups {
            if let Role::HasValue(c) | Role::OneValue(c) = *role {
                choices.insert(p.choices[c].name.as_str());
            }
        }
        choices.into_iter().collect()
    }

    /// The constraints involved as a text names them: the many cases of one rule together.
    pub(super) fn rules(p: &Problem, groups: &[Role]) -> Vec<String> {
        let mut rules: Vec<(String, Vec<String>)> = vec![];
        for role in groups {
            let Role::Constraint(i) = *role else {
                continue;
            };
            let c = &p.constraints[i];
            let (rule, case) = c.label_parts();
            let rule = if c.named {
                format!("#{} {}", c.input + 1, quoted(rule))
            } else {
                rule.to_string()
            };
            let case = case.map(|which| format!("{} (expanded #{})", quoted(which), i + 1));
            match (rules.last_mut(), case) {
                (Some((last, cases)), Some(case)) if *last == rule => cases.push(case),
                (_, case) => rules.push((rule, case.into_iter().collect())),
            }
        }
        let text = |(rule, cases): (String, Vec<String>)| match &cases[..] {
            [] => rule,
            [one] => format!("{rule} for {one}"),
            many => format!("{rule} for {}", some_of(many)),
        };
        rules.into_iter().map(text).collect()
    }

    /// The numbers the constraints named speak of: their ranges count in what cannot hold.
    pub(super) fn ranges(p: &Problem, groups: &[Role]) -> Vec<String> {
        let mut numbers = BTreeSet::new();
        let mut lits: Vec<Lit> = vec![];
        for role in groups {
            let Role::Constraint(i) = *role else {
                continue;
            };
            match &p.constraints[i].kind {
                Kind::Any(of) | Kind::All(of) | Kind::Parity { of, .. } => lits.extend(of),
                Kind::If { when, then, .. } => lits.extend(when.iter().chain(then)),
                Kind::Count { when, of, .. } => lits.extend(when.iter().chain(of)),
                Kind::Sum { when, of, .. } => {
                    lits.extend(when);
                    for (_, item) in of {
                        match item {
                            Item::Lit(l) => lits.push(*l),
                            Item::Number(n) => {
                                numbers.insert(*n);
                            }
                        }
                    }
                }
                Kind::Connected { places, .. } => lits.extend(places),
                Kind::Apart { blocks, .. } => {
                    let measures = blocks.iter().flat_map(|b| &b.axes);
                    for m in measures.flat_map(|&(at, size)| [at, size]) {
                        if let Measure::Number(n) = m {
                            numbers.insert(n);
                        }
                    }
                }
                Kind::AllDifferent(_) | Kind::Allowed { .. } => {}
            }
        }
        numbers.extend(lits.iter().filter_map(|l| match l.atom {
            Atom::AtLeast(n, _) | Atom::Equal(n, _) => Some(n),
            _ => None,
        }));
        numbers
            .into_iter()
            .map(|n| {
                let Range { name, min, max } = &p.numbers[n];
                format!("{} ({min} to {max})", label(name))
            })
            .collect()
    }

    pub(super) fn involved_text(p: &Problem, groups: &[Role]) -> String {
        let choices = Self::involved_choices(p, groups);
        let mut parts = Self::rules(p, groups);
        if !choices.is_empty() {
            parts.push(format!("the choices {}", choice_names(&choices)));
        }
        let ranges = Self::ranges(p, groups);
        if !ranges.is_empty() {
            parts.push(format!("with the ranges of {}", some_of(&ranges)));
        }
        parts.join("; ")
    }

    /// The map with a symbol per place, a line per row.
    pub(super) fn drawing(p: &Problem, a: &Assignment) -> Option<String> {
        let d = p.draw.as_ref()?;
        let shown = |cell: &Vec<(char, Lit)>| {
            cell.iter()
                .find(|(_, l)| p.truth(a, l))
                .map_or(d.other, |(c, _)| *c)
        };
        let mut drawing = String::new();
        for (i, row) in d.cells.chunks(d.width).enumerate() {
            if i != 0 {
                drawing.push('\n');
            }
            drawing.extend(row.iter().map(shown));
        }
        Some(drawing)
    }

    pub(super) fn solution_text(p: &Problem, a: &Assignment) -> String {
        use std::fmt::Write as _;
        let mut text = String::new();
        let mut pick = |name: &str, value: &str| {
            if !text.is_empty() {
                text.push_str("; ");
            }
            text.push_str(&label(name));
            text.push_str(" = ");
            text.push_str(value);
        };
        for (c, &j) in p.choices.iter().zip(&a.picks) {
            if p.shows(&c.name) {
                pick(&c.name, &label(&c.values[j]));
            }
        }
        for (n, v) in p.numbers.iter().zip(&a.numbers) {
            if p.shows(&n.name) {
                pick(&n.name, &v.to_string());
            }
        }

        // Count only visible facts. Once their total exceeds 40 the false
        // names are omitted. Store at most 40 of those names.
        let mut on = Vec::new();
        let mut off = Vec::new();
        let mut off_count = 0;
        for (name, &value) in p.facts.iter().zip(&a.facts) {
            if !p.shows(name) {
                continue;
            }
            if value {
                on.push(name.as_str());
            } else {
                off_count += 1;
                if on.len() + off_count <= 40 {
                    off.push(name.as_str());
                }
            }
        }
        if !on.is_empty() || off_count > 0 {
            let (yes, no) = if p.show.is_empty() {
                ("true", "false")
            } else {
                ("Shown true facts", "Shown false facts")
            };
            let list = |out: &mut String, names: &[&str]| {
                if names.is_empty() {
                    out.push_str("none");
                }
                for (i, name) in names.iter().enumerate() {
                    if i != 0 {
                        out.push_str(", ");
                    }
                    out.push_str(&label(name));
                }
            };
            if !text.is_empty() {
                text.push('\n');
            }
            text.push_str(yes);
            text.push_str(": ");
            list(&mut text, &on);
            write!(text, "\n{no}: ").unwrap();
            if off_count == 0 || off_count + on.len() <= 40 {
                list(&mut text, &off);
            } else {
                write!(text, "{off_count} (names omitted)").unwrap();
            }
        }
        if let Some(drawing) = Self::drawing(p, a) {
            if !text.is_empty() {
                text.push('\n');
            }
            text.push_str(&drawing);
        } else if text.is_empty() && !p.show.is_empty() {
            text.push_str("No names match the display filter.");
        }
        text
    }

    /// The answer as the model reads it. Returns UNKNOWN for any problem
    /// other than the original or one of its clones.
    pub fn text(&self, p: &Problem) -> String {
        self.text_with_counts(p, self.counts(p))
    }

    // Only the paired tool response needs both views. Check provenance and
    // compute any certified counts once, before rendering either view.
    pub(super) fn outcome(&self, p: &Problem) -> Outcome {
        let counts = self.counts(p);
        Outcome::ok(self.text_with_counts(p, counts))
            .with_structured(self.json_with_counts(p, counts))
    }

    fn text_with_counts(&self, p: &Problem, counts: Option<SolutionCounts>) -> String {
        let Some(counts) = counts else {
            return "UNKNOWN: this answer belongs to a different problem.".into();
        };
        let mut out = vec![];
        match &self.status {
            Status::Unknown if p.placement_only() => {
                return "UNKNOWN: direct placement on this large linked map did not produce a checked layout. Try another seed or smaller areas. General search was not run.".into();
            }
            Status::Unknown => {
                return format!(
                    "UNKNOWN: neither a solution nor a proof within this call's limits \
                     ({} conflicts searched). Try another \"seed\", loosen the tightest count, \
                     narrow the ranges of the numbers, or solve it in parts: fix what the first \
                     part gives with \"all\".",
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
                let choices = Self::involved_choices(p, groups);
                let rules = Self::rules(p, groups);
                out.extend(rules.into_iter().map(|r| format!("- {r}")));
                if !choices.is_empty() {
                    out.push(format!(
                        "- the choices {} (each takes exactly one value)",
                        choice_names(&choices)
                    ));
                }
                out.push(if *smallest {
                    "None of these can be dropped: change or remove one of them.".into()
                } else {
                    "This set may not be the smallest.".into()
                });
                let ranges = Self::ranges(p, groups);
                if !ranges.is_empty() {
                    out.push(format!(
                        "Taken as given: the ranges of {}.",
                        some_of(&ranges)
                    ));
                }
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
        let n = counts.listed;
        out.push(if n == 1 {
            "SOLUTION, checked against every constraint:".to_string()
        } else {
            format!("{n} SOLUTIONS, each checked against every constraint:")
        });
        // The model may only receive text. Put the scope before long listings.
        if !p.show.is_empty() || p.draw.is_some() {
            out.push(
                "Counts refer to full assignments. Different assignments may look identical here."
                    .into(),
            );
        }
        if n >= p.solutions {
            out.push("Listing limit reached.".into());
        }
        if p.differ > 1 {
            out.push(format!(
                "Minimum requested distance = {}. Closer assignments may exist.",
                p.differ
            ));
        }
        out.push(match counts.total {
            Some(total) => format!("Exact total = {total}."),
            None => "Total unknown.".into(),
        });
        if p.objective.is_some() {
            out.push(match counts.optimal {
                Some(optimal) => format!("Exact optimal count = {optimal}."),
                None => "Optimal count unknown.".into(),
            });
        }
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
            let value = p.value_at(*cost);
            let (word, done) = match sense {
                Sense::Minimize => ("LEAST", "minimized"),
                Sense::Maximize => ("MOST", "maximized"),
            };
            let shown = if p.counts_literals() {
                format!("{value} of the {} {done} true", of.len())
            } else {
                format!("{value}, the total {done}")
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
                Settled::Open => match self.floor {
                    Some(floor) => format!(
                        "{word} FOUND: {shown}; nothing {} {} exists (constraints added up on the \
                         request), what lies between is open within this call's limits.",
                        if *sense == Sense::Minimize { "below" } else { "above" },
                        p.value_at(floor)
                    ),
                    None => format!(
                        "{word} FOUND: {shown}; whether better exists is open within this call's limits."
                    ),
                },
            });
        }
        let far = match p.differ {
            1 => String::new(),
            d => format!(" DIFFERENT ENOUGH ({d} OR MORE)"),
        };
        let as_good = match (&self.others, self.within()) {
            (Some(_), Some(_)) => format!("{far} AS GOOD"),
            _ => far.clone(),
        };
        match &self.others {
            Some(Settled::Proved { checker, .. }) => out.push(format!(
                "NO OTHER SOLUTION{as_good}, proved ({}).{}",
                checker_words(*checker),
                if as_good == far {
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

    pub(super) fn settled_json(p: &Problem, s: &Settled) -> Value {
        let (groups, mut result) = match s {
            Settled::Proved {
                checker,
                groups,
                smallest,
            } => (
                groups,
                json!({"proved":true,"by":checker_key(*checker),"smallest":smallest}),
            ),
            Settled::Unchecked { groups } => {
                (groups, json!({"proved":false,"refuted_unchecked":true}))
            }
            Settled::Open => return json!({"proved":false}),
        };
        // Keep the existing labels, including duplicates. Match their order
        // exactly and do not count domain, cost or blocking groups as rules.
        let ids = groups.iter().filter_map(|role| match *role {
            Role::Constraint(i) => Some(i),
            _ => None,
        });
        result["constraints"] = ids
            .clone()
            .map(|i| {
                let c = &p.constraints[i];
                if c.named {
                    format!("\"{}\"", c.name)
                } else {
                    c.name.clone()
                }
            })
            .collect();
        result["choices"] = Value::from(Self::involved_choices(p, groups));
        if ids
            .clone()
            .any(|i| p.constraints[i].named || p.constraints[i].case_len != 0)
        {
            result["constraint_refs"] = Value::Array(
                ids.map(|i| {
                    json!({
                        "input":p.constraints[i].input+1,"expanded":i+1
                    })
                })
                .collect(),
            );
        }
        result
    }

    /// The answer as data, for a host. `counts.total` and `counts.optimal`
    /// are null unless the corresponding count is proved. A different problem yields
    /// `problem_mismatch` without any model or proof from the original.
    pub fn json(&self, p: &Problem) -> Value {
        self.json_with_counts(p, self.counts(p))
    }

    fn json_with_counts(&self, p: &Problem, counts: Option<SolutionCounts>) -> Value {
        let Some(counts) = counts else {
            return json!({"status":"unknown", "error":"problem_mismatch", "solutions":[]});
        };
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
                // Move the owned fields into the result. Passing an existing
                // object to json! would serialize its entire contents again.
                let mut on = Vec::new();
                let mut off = Vec::new();
                for (name, &value) in p.facts.iter().zip(&a.facts) {
                    let names = if value { &mut on } else { &mut off };
                    names.push(Value::String(name.clone()));
                }
                let mut v = Value::from_iter([
                    ("choices", Value::Object(choices)),
                    ("true", Value::Array(on)),
                    ("false", Value::Array(off)),
                    ("cost", Value::from(p.cost(a))),
                ]);
                if !p.numbers.is_empty() {
                    let numbers = p.numbers.iter().zip(&a.numbers);
                    let numbers: serde_json::Map<String, Value> = numbers
                        .map(|(n, &x)| (n.name.clone(), Value::from(x)))
                        .collect();
                    v["numbers"] = Value::from(numbers);
                }
                if let Some(value) = p.value(a) {
                    v["value"] = json!(value);
                }
                if let Some(drawing) = Self::drawing(p, a) {
                    v["drawing"] = Value::String(drawing);
                }
                v
            })
            .collect();
        let status = match self.status {
            Status::Solved => "solved",
            Status::Impossible(Settled::Proved { .. }) => "impossible",
            Status::Impossible(_) | Status::Unknown => "unknown",
        };
        let mut v = Value::from_iter([
            ("status", Value::from(status)),
            ("solutions", Value::Array(solutions)),
            ("conflicts", Value::from(self.conflicts)),
            (
                "counts",
                json!({"listed": counts.listed, "total": counts.total, "optimal": counts.optimal}),
            ),
        ]);
        if let Status::Impossible(s) = &self.status {
            v["conflicting"] = Self::settled_json(p, s);
        }
        if let Some(s) = &self.others {
            v["no_other"] = Self::settled_json(p, s);
            if p.differ > 1 {
                v["no_other"]["differ"] = json!(p.differ);
            }
            if let Some(cost) = self.within() {
                v["no_other"]["cost_at_most"] = json!(cost);
            }
        }
        if let Some((cost, s)) = &self.best {
            v["best"] = Value::from_iter([
                ("cost", Value::from(*cost)),
                ("value", Value::from(p.value_at(*cost))),
                ("proof", Self::settled_json(p, s)),
            ]);
            if let (Settled::Open, Some(floor)) = (s, self.floor) {
                v["best"]["no_better_than"] = json!(p.value_at(floor));
            }
        }
        v
    }
}
