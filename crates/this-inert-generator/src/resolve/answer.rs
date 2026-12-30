//! The answer, in words and in data.
use super::*;
use serde_json::json;

/// Literals of a rule written out in the text before the rest is counted.
const SHOWN: usize = 6;
/// Statements and rules listed one a line in the text before the rest is counted.
const LINES: usize = 40;
/// Characters of consequences listed in the text; the structured result has them all.
const TEXT_LIST: usize = 6_000;

fn listed(t: &Theory, of: &[Lit]) -> String {
    let mut names: Vec<String> = of.iter().take(SHOWN).map(|&l| t.name(l)).collect();
    if of.len() > SHOWN {
        names.push(format!("… ({} in all)", of.len()));
    }
    names.join(", ")
}

fn body_words(t: &Theory, body: &Body) -> String {
    match body {
        Body::If { when, then, any } => {
            let then = if *any && then.len() > 1 {
                format!("one of {}", listed(t, then))
            } else {
                listed(t, then)
            };
            if when.is_empty() {
                format!("always {then}")
            } else {
                format!("if {} then {then}", listed(t, when))
            }
        }
        Body::Never(of) if of.len() == 1 => format!("never {}", listed(t, of)),
        Body::Never(of) => format!("never {} together", listed(t, of)),
        Body::Any(of) => format!("one of {}", listed(t, of)),
        Body::Count { min, max, of } => {
            let count = match (*min, *max) {
                (0, max) => format!("at most {max}"),
                (min, max) if min == max => format!("exactly {min}"),
                (min, usize::MAX) => format!("at least {min}"),
                (min, max) => format!("between {min} and {max}"),
            };
            format!("{count} of {}", listed(t, of))
        }
    }
}

/// A statement or a rule as the answer words it. In a theory a call speaks over, what the
/// host stated says so.
pub(super) fn item_words(t: &Theory, what: &What, trust: Option<u32>, origin: Origin) -> String {
    let host = match (t.speaker, origin) {
        (Some(_), Origin::Host) => " [host]",
        _ => "",
    };
    let cost = |trust: Option<u32>| match trust {
        Some(n) => format!(" (trust {n})"),
        None => String::new(),
    };
    match what {
        What::Statement { said, lit } => {
            let name = t.name(*lit);
            match said {
                Said::Known => format!("known \"{name}\"{host}"),
                Said::Assumed => format!("assumed \"{name}\"{}{host}", cost(trust)),
                Said::Supposed => format!("supposed \"{name}\"{host}"),
                Said::Stated => format!("stated as known \"{name}\", held as an assumption"),
            }
        }
        What::Rule { number, name, body } => {
            let shown = match name {
                Some(name) => format!("\"{name}\""),
                None => body_words(t, body),
            };
            format!("rule {number} ({shown}){}{host}", cost(trust))
        }
        What::Domain(c) => format!(
            "the choice {} (exactly one value){host}",
            t.choices[*c as usize].name
        ),
    }
}

fn checker_words(c: Checker) -> &'static str {
    match c {
        Checker::Harnais(Certificate::Hall) => "Hall violation checked by the Harnais",
        Checker::Harnais(Certificate::Parity) => "parity argument checked by the Harnais",
        Checker::Harnais(Certificate::Rup) => "RUP proof checked by the Harnais",
        Checker::Replay => "RUP proof replayed by an independent checker",
        Checker::Propagation => "unit propagation on what is stated",
        Checker::Evident => "a rule that cannot hold as written",
    }
}

fn checker_key(c: Checker) -> &'static str {
    match c {
        Checker::Harnais(Certificate::Hall) => "harnais:hall",
        Checker::Harnais(Certificate::Parity) => "harnais:parity",
        Checker::Harnais(Certificate::Rup) => "harnais:rup",
        Checker::Replay => "rup-replay",
        Checker::Propagation => "propagation",
        Checker::Evident => "evident",
    }
}

impl Answer {
    pub(super) fn blank(t: &Theory) -> Self {
        Answer {
            source: t.answer_source(),
            status: Status::Open,
            known_holds: false,
            conflict: None,
            repairs: vec![],
            cheapest_proved: false,
            no_other_repair: None,
            repairs_open: false,
            consequences: vec![],
            unexamined: 0,
            derived: false,
            why: vec![],
            conflicts: 0,
            beyond: vec![],
        }
    }

    /// The answer was found on a part of a larger theory, read with `facts`: statements
    /// that hold as known a claim the rest names too ([`Theory::named_elsewhere`]), and
    /// statements and rules such a claim follows from. Dropped, one of them leaves the
    /// claim to whatever else is said of it, and that was not read: a ground found needed
    /// on the part alone is not said to be. Found not needed, it is not needed on the
    /// whole either.
    pub(super) fn read_with(&mut self, facts: &[ItemId]) {
        for reason in &mut self.why {
            for ground in &mut reason.from {
                if ground.needed == Some(true) && facts.binary_search(&ground.item).is_ok() {
                    ground.needed = None;
                    self.beyond.push(ground.item);
                }
            }
        }
        self.beyond.sort_unstable();
        self.beyond.dedup();
    }

    /// Literals a statement already says at this level: no news in the text.
    /// What is stated at a level, as a set: a consequence is looked up in it, and a host
    /// states as many things as it has consequences.
    fn said(t: &Theory, level: Level) -> std::collections::BTreeSet<Lit> {
        t.items
            .iter()
            .filter_map(|item| match item.what {
                What::Statement { said, lit } => {
                    let firm = matches!(said, Said::Known | Said::Supposed);
                    (firm == (level == Level::Certain)).then_some(lit)
                }
                _ => None,
            })
            .collect()
    }

    fn list(t: &Theory, lits: &[Lit]) -> String {
        let mut out = String::new();
        for (i, &l) in lits.iter().enumerate() {
            let name = t.name(l);
            if out.len() + name.len() > TEXT_LIST {
                out.push_str(&format!(
                    "… {} more in the structured result",
                    lits.len() - i
                ));
                break;
            }
            if i > 0 {
                out.push_str(", ");
            }
            out.push_str(&name);
        }
        out
    }

    fn supposes(t: &Theory) -> bool {
        t.items.iter().any(|item| {
            matches!(
                item.what,
                What::Statement {
                    said: Said::Supposed,
                    ..
                }
            )
        })
    }

    /// One statement or rule a line, the first of them: the structured result has them all.
    fn bullets(lines: impl ExactSizeIterator<Item = String>, out: &mut Vec<String>) {
        let more = lines.len().saturating_sub(LINES);
        out.extend(lines.take(LINES).map(|line| format!("- {line}")));
        if more > 0 {
            out.push(format!("- … {more} more in the structured result"));
        }
    }

    fn conflict_text(&self, t: &Theory, out: &mut Vec<String>) {
        let Some(conflict) = &self.conflict else {
            return;
        };
        let contradiction = self.status == Status::Contradiction;
        let (word, what) = if contradiction {
            (
                "CONTRADICTION",
                "what is known and the rules cannot hold together",
            )
        } else {
            ("CONFLICT", "these cannot all hold together")
        };
        out.push(match conflict.proof {
            Some(checker) => format!("{word}, proved ({}): {what}:", checker_words(checker)),
            None => format!(
                "{word} FOUND, NOT PROVED: the search refuted these together, but its \
                 refutation could not be checked within this call's limits:"
            ),
        });
        let lines = conflict.items.iter().map(|&i| t.describe(i));
        Self::bullets(lines, out);
        out.push(
            match (conflict.smallest, contradiction) {
                (true, true) => {
                    "None of these can be dropped, and none is an assumption that could be \
                     given up: correct what is stated as known, or a rule. Nothing else is \
                     reported: from a contradiction anything follows."
                }
                (false, true) => {
                    "This set may not be the smallest. Correct what is stated as known, or a \
                     rule. Nothing else is reported: from a contradiction anything follows."
                }
                (true, false) => "None of these can be dropped.",
                (false, false) => "This set may not be the smallest.",
            }
            .into(),
        );
    }

    fn repairs_text(&self, t: &Theory, out: &mut Vec<String>) {
        let host_first = t.demoted()
            && !self.repairs.is_empty()
            && (t.gives_elsewhere
                || t.items
                    .iter()
                    .any(|it| it.origin == Origin::Host && it.trust.is_some()));
        if host_first {
            out.push(
                "REPAIR ORDER: minimize the host's loss first, then the call's. Cost is their sum."
                    .into(),
            );
        }
        for (i, repair) in self.repairs.iter().enumerate() {
            let mut what: Vec<String> = repair
                .give_up
                .iter()
                .take(LINES)
                .map(|&g| t.describe(g))
                .collect();
            if repair.give_up.len() > LINES {
                let more = repair.give_up.len() - LINES;
                what.push(format!("{more} more in the structured result"));
            }
            let head = match (i, self.cheapest_proved) {
                (0, true) if host_first => {
                    format!(
                        "REPAIR, proved optimal in this order (cost {})",
                        repair.cost
                    )
                }
                (0, false) if host_first => {
                    format!("REPAIR, optimality unproved (cost {})", repair.cost)
                }
                (0, true) => format!("REPAIR, proved the cheapest (cost {})", repair.cost),
                (0, false) => format!(
                    "REPAIR, the cheapest found, not proved so (cost {})",
                    repair.cost
                ),
                _ => format!("REPAIR {} (cost {})", i + 1, repair.cost),
            };
            out.push(format!(
                "{head}: give up {}. The rest then holds together (checked).",
                what.join(" and ")
            ));
        }
        if self.status != Status::Conflict {
            return;
        }
        out.push(match (self.no_other_repair, self.repairs_open) {
            (Some(true), _) if self.repairs.is_empty() => {
                "NO REPAIR: no assumption given up makes the rest hold together (proved).".into()
            }
            (Some(true), _) => "NO OTHER REPAIR, proved: any other way gives up at least all of \
                                one of these."
                .into(),
            (Some(false), _) => {
                "No other repair was found; that there is none is not proved.".into()
            }
            (None, true) => "The search for repairs stopped at this call's limits.".into(),
            (None, false) => "Other repairs may exist: ask for more with \"repairs\".".into(),
        });
    }

    fn consequences_text(&self, t: &Theory, out: &mut Vec<String>) {
        if !self.derived {
            return;
        }
        let of = |level: Level, proved: bool| -> Vec<Lit> {
            let said = Self::said(t, level);
            self.consequences
                .iter()
                .filter(|c| c.level == level && c.proof.is_some() == proved)
                .map(|c| c.lit)
                .filter(|l| !said.contains(l))
                .collect()
        };
        let source = if Self::supposes(t) {
            "known and supposed"
        } else {
            "known"
        };
        let certain = of(Level::Certain, true);
        out.push(if certain.is_empty() {
            format!("CERTAIN: nothing beyond what is stated as {source}.")
        } else {
            format!(
                "CERTAIN (follows from what is {source} and the rules alone): {}",
                Self::list(t, &certain)
            )
        });
        let assumed = t.items.iter().any(|i| i.trust.is_some());
        match self.status {
            Status::Consistent if assumed => {
                let expected = of(Level::Expected, true);
                out.push(if expected.is_empty() {
                    "EXPECTED: nothing more follows once the assumptions hold.".into()
                } else {
                    format!(
                        "EXPECTED (follows once the assumptions hold as well): {}",
                        Self::list(t, &expected)
                    )
                });
            }
            Status::Conflict if !self.repairs.is_empty() => {
                let after = of(Level::Repaired, true);
                out.push(if after.is_empty() {
                    "AFTER THE REPAIR: nothing more follows once the first repair is made.".into()
                } else {
                    format!(
                        "AFTER THE REPAIR (follows once the first repair is made): {}",
                        Self::list(t, &after)
                    )
                });
            }
            Status::Conflict => out.push(
                "EXPECTED: not reported: no repair of the assumptions was settled within this \
                 call's limits."
                    .into(),
            ),
            Status::Open if assumed => out.push(
                "EXPECTED: not reported; whether the assumptions hold together is open.".into(),
            ),
            _ => {}
        }
        let unchecked: Vec<Lit> = [Level::Certain, Level::Expected, Level::Repaired]
            .into_iter()
            .flat_map(|level| of(level, false))
            .collect();
        if !unchecked.is_empty() {
            out.push(format!(
                "FOUND BUT NOT CHECKED within this call's limits, not to be taken as proved: {}",
                Self::list(t, &unchecked)
            ));
        }
        if self.unexamined > 0 {
            out.push(format!(
                "{} more literals were not examined within this call's limits.",
                self.unexamined
            ));
        }
    }

    fn why_text(&self, t: &Theory, out: &mut Vec<String>) {
        for reason in &self.why {
            let name = t.name(reason.lit);
            let supposed = reason.from.iter().any(|g| {
                matches!(
                    t.items[g.item.0].what,
                    What::Statement {
                        said: Said::Supposed,
                        ..
                    }
                )
            });
            let level = match reason.level {
                Some(Level::Certain) if supposed => "given what is supposed",
                Some(Level::Certain) => "certain",
                Some(Level::Repaired) => "once the first repair is made",
                _ => "once the assumptions hold",
            };
            let proof = reason.proof.map(checker_words).unwrap_or("not checked");
            match reason.verdict {
                Verdict::Follows | Verdict::RuledOut => {
                    let (word, link) = match reason.verdict {
                        Verdict::Follows => ("FOLLOWS", "from"),
                        _ => ("RULED OUT", "by"),
                    };
                    out.push(format!("WHY {name}: {word}, {level} ({proof}), {link}:"));
                    let lines = reason.from.iter().map(|ground| {
                        let needed = match ground.needed {
                            Some(true) => " — needed: without it, this no longer holds",
                            Some(false) => " — not needed: something else gives it as well",
                            None if self.beyond.binary_search(&ground.item).is_err() => "",
                            // The statement that holds as known a claim the rest names…
                            None if t.states_elsewhere(ground.item) => {
                                " — held as known: whether the rest of the host gives it \
                                 as well was not looked into"
                            }
                            // … or a statement or a rule that such a claim follows from.
                            None => {
                                " — gives a claim held for certain: whether the rest of \
                                 the host gives that claim as well was not looked into"
                            }
                        };
                        format!("{}{needed}", t.describe(ground.item))
                    });
                    Self::bullets(lines, out);
                    if !reason.smallest {
                        out.push("This set may not be the smallest.".into());
                    }
                }
                Verdict::Open if reason.unmentioned => out.push(format!(
                    "WHY {name}: OPEN: no statement and no rule mentions it (check the name)."
                )),
                Verdict::Open => out.push(format!(
                    "WHY {name}: OPEN: neither it nor its opposite follows{}; a checked \
                     scenario has it, another does not.",
                    match (self.status, self.repairs.is_empty()) {
                        (Status::Consistent, _) => "",
                        (Status::Conflict, false) => " even once the first repair is made",
                        _ => " from what is known and the rules alone",
                    }
                )),
                Verdict::Unsettled => {
                    out.push(format!(
                        "WHY {name}: NOT SETTLED within this call's limits."
                    ));
                }
            }
        }
    }

    /// The answer as a model reads it. A different theory or a changed
    /// snapshot yields an explicit unknown without projecting any evidence.
    pub fn text(&self, t: &Theory) -> String {
        if !self.matches_theory(t) {
            return "UNKNOWN: this answer belongs to a different theory snapshot.".into();
        }
        let mut out = vec![];
        match self.status {
            Status::Contradiction => {
                self.conflict_text(t, &mut out);
                return out.join("\n");
            }
            Status::Open if !self.known_holds => {
                return format!(
                    "UNKNOWN: whether what is known holds together was not settled within this \
                     call's limits ({} conflicts searched). Make the theory smaller, or split it.",
                    self.conflicts
                );
            }
            Status::Open => out.push(
                "UNKNOWN: what is known holds together (checked), but whether the assumptions \
                 can all be kept was not settled within this call's limits."
                    .into(),
            ),
            Status::Consistent => out.push(
                "CONSISTENT: everything stated holds together (one scenario checked against \
                 each statement and each rule as written)."
                    .into(),
            ),
            Status::Conflict => {
                self.conflict_text(t, &mut out);
                self.repairs_text(t, &mut out);
            }
        }
        self.consequences_text(t, &mut out);
        self.why_text(t, &mut out);
        out.join("\n")
    }

    fn item_json(t: &Theory, id: ItemId) -> Value {
        let item = &t.items[id.0];
        let origin = match item.origin {
            Origin::Host => "host",
            Origin::Call => "call",
        };
        let mut v = Value::from_iter([
            ("id", Value::from(id.0)),
            ("text", Value::String(t.describe(id))),
            ("trust", Value::from(item.trust)),
            ("origin", Value::from(origin)),
        ]);
        match &item.what {
            What::Statement { said, lit } => {
                v["kind"] = json!(match said {
                    Said::Known => "known",
                    Said::Assumed => "assumed",
                    Said::Supposed => "supposed",
                    Said::Stated => "stated",
                });
                v["literal"] = Value::String(t.name(*lit));
            }
            What::Rule { number, name, .. } => {
                v["kind"] = json!("rule");
                v["rule"] = json!(number);
                v["name"] = json!(name);
            }
            What::Domain(c) => {
                v["kind"] = json!("choice");
                v["choice"] = json!(t.choices[*c as usize].name);
            }
        }
        v
    }

    /// The answer as data, for a host. Supplying a different source
    /// returns an open result with the error code `theory_mismatch`.
    pub fn json(&self, t: &Theory) -> Value {
        if !self.matches_theory(t) {
            return json!({"status":"open", "known_holds":false, "error":"theory_mismatch"});
        }
        let mut v = json!({
            "status": match self.status {
                Status::Consistent => "consistent",
                Status::Conflict => "conflict",
                Status::Contradiction => "contradiction",
                Status::Open => "open",
            },
            "known_holds": self.known_holds,
            "conflicts": self.conflicts,
        });
        // Move each item into its array once. Using json! on a built Value
        // would recursively serialize all its children again.
        let items =
            |ids: &[ItemId]| -> Value { ids.iter().map(|&id| Self::item_json(t, id)).collect() };
        if let Some(conflict) = &self.conflict {
            v["conflict"] = Value::from_iter([
                ("items", items(&conflict.items)),
                ("smallest", Value::from(conflict.smallest)),
                ("proved", Value::from(conflict.proof.is_some())),
                ("by", Value::from(conflict.proof.map(checker_key))),
            ]);
        }
        if self.status == Status::Conflict {
            v["repairs"] = self
                .repairs
                .iter()
                .map(|r| {
                    Value::from_iter([
                        ("give_up", items(&r.give_up)),
                        ("cost", Value::from(r.cost)),
                    ])
                })
                .collect();
            if t.demoted() {
                v["repair_order"] = json!(["host_cost", "call_cost"]);
                for (i, r) in self.repairs.iter().enumerate() {
                    let host_cost: u64 = r
                        .give_up
                        .iter()
                        .filter(|&&id| t.origin_of(id) == Origin::Host)
                        .map(|&id| u64::from(t.trust_of(id).unwrap_or(0)))
                        .sum();
                    v["repairs"][i]["host_cost"] = json!(host_cost);
                    v["repairs"][i]["call_cost"] = json!(r.cost - host_cost);
                }
            }
            v["cheapest_proved"] = json!(self.cheapest_proved);
            v["no_other_repair"] = json!(self.no_other_repair == Some(true));
            v["repairs_open"] = json!(self.repairs_open);
        }
        if self.derived {
            let names = |level: Level, proved: bool| {
                self.consequences
                    .iter()
                    .filter(move |c| c.level == level && c.proof.is_some() == proved)
                    .map(|c| t.name(c.lit))
            };
            v["certain"] = names(Level::Certain, true).collect();
            if self.status == Status::Consistent {
                v["expected"] = names(Level::Expected, true).collect();
            }
            if self.status == Status::Conflict && !self.repairs.is_empty() {
                v["after_repair"] = names(Level::Repaired, true).collect();
            }
            v["unchecked"] = names(Level::Certain, false)
                .chain(names(Level::Expected, false))
                .chain(names(Level::Repaired, false))
                .collect();
            v["unexamined"] = json!(self.unexamined);
        }
        if !self.why.is_empty() {
            let why: Vec<Value> = self
                .why
                .iter()
                .map(|r| {
                    let from: Vec<Value> = r
                        .from
                        .iter()
                        .map(|g| {
                            let mut item = Self::item_json(t, g.item);
                            item["needed"] = json!(g.needed);
                            // Named only where it applies: not the limits, the scope.
                            if g.needed.is_none() && self.beyond.binary_search(&g.item).is_ok() {
                                item["needed_elsewhere"] = json!("unexamined");
                            }
                            item
                        })
                        .collect();
                    let verdict = match r.verdict {
                        Verdict::Follows => "follows",
                        Verdict::RuledOut => "ruled_out",
                        Verdict::Open => "open",
                        Verdict::Unsettled => "unsettled",
                    };
                    let level = r.level.map(|l| match l {
                        Level::Certain => "certain",
                        Level::Expected => "expected",
                        Level::Repaired => "after_repair",
                    });
                    Value::from_iter([
                        ("literal", Value::String(t.name(r.lit))),
                        ("verdict", Value::from(verdict)),
                        ("level", Value::from(level)),
                        ("from", Value::Array(from)),
                        ("smallest", Value::from(r.smallest)),
                        ("proved", Value::from(r.proof.is_some())),
                        ("by", Value::from(r.proof.map(checker_key))),
                        ("unmentioned", Value::from(r.unmentioned)),
                    ])
                })
                .collect();
            v["why"] = Value::Array(why);
        }
        v
    }
}
