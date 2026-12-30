//! Where a theory does not hold together.
//!
//! A call bound to a host is answered on what its names reach, and says nothing of the
//! rest but how many parts of it do not hold; over a store, it does not look at the rest
//! at all. A fact held as known and assumed false somewhere, two facts that rule each
//! other out, a claim refuted and still assumed: none of these is shown to a call that
//! names something else. An audit reads the whole theory once, part by part, and shows
//! each part that does not hold together with what it would take to mend it.
//!
//! Its cost is that of reading the host, not of what a call is about: it is asked for by
//! name, not on every call.
use super::focus::{Certainty, Parts};
use super::*;
use serde_json::json;
use std::collections::BTreeSet;

/// How many parts that do not hold an audit shows when the call does not say.
const SHOWN: usize = 5;
/// And the most a call may ask for.
const MOST_SHOWN: usize = 50;
/// Up to this many names are given for a part: enough to find it again.
const NAMED: usize = 8;
/// Up to this many parts that are not shown, or not settled, are given a name each.
const LISTED: usize = 32;

/// The parts of a theory, each read on its own ([`Theory::audit`]).
#[derive(Debug, Clone)]
pub struct Audit {
    /// The parts that say something, and the statements and rules in all.
    parts: usize,
    statements: usize,
    /// The parts that do not hold together, read on their own: the first of them, as many
    /// as were asked for.
    shown: Vec<Torn>,
    /// How many do not hold together in all.
    torn: usize,
    /// A literal of each part that does not hold and is not shown: asking `why` of it
    /// reads that part.
    others: Vec<String>,
    /// How many the limits did not settle, and a literal of each.
    unsettled: usize,
    open: Vec<String>,
}

/// A part that does not hold together, as a theory of its own.
#[derive(Debug, Clone)]
struct Torn {
    theory: Theory,
    /// The place in the host of each statement and rule of `theory`.
    places: Vec<u32>,
    /// Its claims and choices, the first of them.
    names: Vec<String>,
    /// How many it has in all.
    named: usize,
    /// A literal of it to ask `why` of.
    ask: Option<String>,
    answer: Answer,
}

impl Audit {
    /// `certainty` is what of the host links nothing ([`Parts::cut`]).
    pub(super) fn of(host: &Theory, limits: Limits, show: usize, certainty: Certainty) -> Audit {
        let alone = Query {
            why: vec![],
            repairs: 1,
            consequences: false,
        };
        let parts = Parts::cut(host, certainty);
        let mut audit = Audit {
            parts: parts.stated().count(),
            statements: host.items.len(),
            shown: vec![],
            torn: 0,
            others: vec![],
            unsettled: 0,
            open: vec![],
        };
        if parts.loose() {
            // A rule that names nothing is in no part: such a host is one part, read whole.
            let answer = host.resolve(&alone, limits);
            audit.parts = 1;
            let named = host.claims.len() + host.choices.len();
            let names: Vec<String> = (0..named.min(NAMED))
                .map(|node| match node.checked_sub(host.claims.len()) {
                    None => host.claims[node].clone(),
                    Some(choice) => host.choices[choice].name.clone(),
                })
                .collect();
            let first = (named > 0).then(|| host.literal_of(0));
            match answer.status {
                Status::Consistent => {}
                Status::Open => {
                    audit.unsettled = 1;
                    audit.open.extend(first);
                }
                Status::Conflict | Status::Contradiction => {
                    audit.torn = 1;
                    if show > 0 {
                        audit.shown.push(Torn {
                            theory: host.clone(),
                            places: (0..host.items.len() as u32).collect(),
                            names,
                            named,
                            ask: first,
                            answer,
                        });
                    } else {
                        audit.others.extend(first);
                    }
                }
            }
            return audit;
        }
        let judged = parts.judge(host, None, limits);
        let first = |part: u32| parts.handle(host, part);
        audit.torn = judged.torn.len();
        audit.unsettled = judged.open.len();
        audit.open.extend(
            judged
                .open
                .iter()
                .filter_map(|&part| first(part))
                .take(LISTED),
        );
        for &part in &judged.torn {
            let read = (audit.shown.len() < show)
                .then(|| parts.take(host, &BTreeSet::from([part])))
                .flatten();
            match read {
                Some(reach) => {
                    let answer = reach.theory.resolve(&alone, limits);
                    audit.shown.push(Torn {
                        names: parts
                            .names(host, part)
                            .take(NAMED)
                            .map(str::to_string)
                            .collect(),
                        named: parts.names(host, part).count(),
                        ask: first(part),
                        theory: reach.theory,
                        places: reach.items,
                        answer,
                    });
                }
                None if audit.others.len() < LISTED => audit.others.extend(first(part)),
                None => {}
            }
        }
        audit
    }

    /// Every part holds together on its own: so does the whole theory.
    pub fn holds(&self) -> bool {
        self.torn == 0 && self.unsettled == 0
    }

    /// How many parts say something.
    pub fn parts(&self) -> usize {
        self.parts
    }

    /// How many parts do not hold together on their own.
    pub fn torn(&self) -> usize {
        self.torn
    }

    /// How many parts the limits did not settle: whether they hold is not known.
    pub fn unsettled(&self) -> usize {
        self.unsettled
    }

    /// What was found, for a reader: a line on the whole, then each part shown with the
    /// answer a call that names it alone would get.
    pub fn text(&self) -> String {
        let (parts, statements) = (self.parts, self.statements);
        let in_parts = match parts {
            1 => "one part".to_string(),
            parts => format!("{parts} parts"),
        };
        let read = format!("{statements} statements and rules read, in {in_parts}");
        let mut out = match (self.torn, self.unsettled) {
            (0, 0) => format!("HOLDS: every part holds together on its own ({read})."),
            (0, open) => format!(
                "UNSETTLED: no part was found not to hold together, but {open} of the \
                 {parts} could not be settled within the limits ({read}): whether the host \
                 holds together is not known."
            ),
            (1, _) if parts == 1 => format!(
                "TORN: what the host holds is one part, and it does not hold together \
                 ({statements} statements and rules read)."
            ),
            (torn, _) => format!(
                "TORN: {torn} of the {parts} parts {} ({statements} statements and rules \
                 read). Nothing in one part bears on another: each is mended on its own, and \
                 asking why of one of its claims says more of it.",
                match torn {
                    1 => "does not hold together on its own",
                    _ => "do not hold together on their own",
                }
            ),
        };
        let quoted = |names: &[String], of: usize| {
            let mut names: Vec<String> = names.iter().map(|name| format!("\"{name}\"")).collect();
            if of > names.len() {
                names.push(format!("and {} more", of - names.len()));
            }
            names.join(", ")
        };
        for (at, part) in self.shown.iter().enumerate() {
            out.push_str(&format!(
                "\n\nPART {} of {}, {} statements and rules about {}:\n{}",
                at + 1,
                self.torn,
                part.places.len(),
                quoted(&part.names, part.named),
                part.answer.text(&part.theory)
            ));
        }
        let hidden = self.torn - self.shown.len();
        if hidden > 0 {
            out.push_str(&format!(
                "\n\nNOT SHOWN: {hidden} more {}.",
                match hidden {
                    1 => "part does not hold together",
                    _ => "parts do not hold together",
                }
            ));
            if !self.others.is_empty() {
                out.push_str(&format!(
                    " Asking why of one of these reads its part: {}.",
                    quoted(&self.others, hidden)
                ));
            }
        }
        if self.unsettled > 0 {
            if self.torn > 0 {
                out.push_str(&format!(
                    "\n\nUNSETTLED: {} more could not be settled within the limits: whether \
                     they hold together is not known.",
                    self.unsettled
                ));
            }
            if !self.open.is_empty() {
                out.push_str(&format!(
                    " Asking why of one of these reads its part, within the limits of that \
                     call: {}.",
                    quoted(&self.open, self.unsettled)
                ));
            }
        }
        out
    }

    /// The same for a program: each statement of a part shown is called by its place in
    /// the whole theory.
    pub fn json(&self) -> Value {
        let status = match (self.torn, self.unsettled) {
            (0, 0) => "holds",
            (0, _) => "unsettled",
            _ => "torn",
        };
        let shown: Vec<Value> = self
            .shown
            .iter()
            .map(|part| {
                let mut answer = part.answer.json(&part.theory);
                renumber(&mut answer, &|id| part.places[id] as usize);
                json!({
                    "names": part.names,
                    "named": part.named,
                    "ask": part.ask,
                    "statements": part.places.len(),
                    "answer": answer,
                })
            })
            .collect();
        json!({
            "status": status,
            "parts": self.parts,
            "statements": self.statements,
            "torn": self.torn,
            "unsettled": self.unsettled,
            "shown": shown,
            "not_shown": self.others,
            "not_settled": self.open,
        })
    }
}

/// The arguments of a call for an audit, as an agent writes them: nothing, or
/// `{"show": n}`. How many parts that do not hold to show in full — five when the call
/// does not say, fifty at most — or what is wrong with the call. For a host that offers
/// the audit without the harness: [`Theory::audit`] takes what this gives.
pub fn audit_shown(arguments: &Value) -> Result<usize, String> {
    let fields = match arguments {
        Value::Null => return Ok(SHOWN),
        Value::Object(fields) => fields,
        _ => return Err("the arguments are an object".into()),
    };
    if let Some(other) = fields.keys().find(|key| *key != "show") {
        return Err(format!(
            "unknown field \"{other}\"; the only one is \"show\""
        ));
    }
    match fields.get("show").map(Value::as_u64) {
        None => Ok(SHOWN),
        Some(Some(show)) if show <= MOST_SHOWN as u64 => Ok(show as usize),
        Some(_) => Err(format!("\"show\" is a count from 0 to {MOST_SHOWN}")),
    }
}

/// The JSON Schema of those arguments.
pub fn audit_parameters() -> Value {
    json!({
        "type": "object",
        "additionalProperties": false,
        "properties": {
            "show": {
                "type": "integer", "minimum": 0, "maximum": MOST_SHOWN,
                "description": "how many of the parts that do not hold together to show in \
                    full; 5 when absent"
            }
        }
    })
}

/// Call each statement of an answer by another place: `id` fields, wherever they are.
pub(super) fn renumber(value: &mut Value, place: &dyn Fn(usize) -> usize) {
    match value {
        Value::Array(values) => values.iter_mut().for_each(|v| renumber(v, place)),
        Value::Object(fields) => {
            for (key, value) in fields.iter_mut() {
                match value.as_u64() {
                    Some(id) if key == "id" => *value = json!(place(id as usize)),
                    _ => renumber(value, place),
                }
            }
        }
        _ => {}
    }
}
