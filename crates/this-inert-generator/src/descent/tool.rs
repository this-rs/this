//! `descend_scales`, the tool as a harness sees it: a descent over what its host holds.
//!
//! The model does not write the thing. The host does ([`Named`]): it says where a descent may
//! start, and what each name points to. The call says where to go down from and what may be
//! spent; the answer says what each scale came to, and — this is the point — what it did *not*
//! look into.
//!
//! A descent settles what it answers, so the tool declares that it writes. A refusal leaves the
//! thing as it was found.
use super::*;
use async_trait::async_trait;
use serde_json::{Value, json};
use std::cell::RefCell;
use std::rc::Rc;
use this_harness::{Declaration, Outcome, ToolCall, ToolSpec, Toolbox};

/// The tool's name, as the model calls it, unless the host gives it another
/// ([`DescentTool::named`]).
pub const TOOL: &str = "descend_scales";

/// A thing a model may ask to go down into: its parts answer to names.
pub trait Named: Scales {
    /// Where a descent may start, by name. What the model is offered.
    fn tops(&mut self) -> Vec<String>;

    /// The part of this name and how much is left in it, or nothing where there is no such part.
    fn named(&mut self, name: &str) -> Option<(Self::Part, i64)>;
}

fn described(name: &str, tops: &[String], note: Option<&str>) -> ToolSpec {
    let mut description: String = "Work a thing out scale after scale, where it is too large to \
        settle at once: the best choice is made for a part, what that leaves open becomes the \
        parts below it, and the same question is asked of each. Where almost nothing is left, \
        nobody goes down: detail is only paid for where something is left. A part that nothing \
        can fill sends its refusal back up, and the choice it hung from is made again without \
        it. Say where to start in \"from\". The answer gives, scale by scale: how many parts, \
        how many of them are PROVED the best there is, what they are worth and what nothing can \
        pass; then what was LET BE (little was left in it) and what was CUT (the work allowed \
        ran out, and it was not looked into at all). A worth below \"at most\" means something \
        is still open. Use it on a thing made of parts made of parts — a shape, a layout, a plan \
        of plans — not on a problem you can state whole: for that, solve_constraints."
        .into();
    if !tops.is_empty() {
        description.push_str(&format!(" Here it starts from: {}.", tops.join(", ")));
    }
    if let Some(note) = note {
        description.push(' ');
        description.push_str(note);
    }
    ToolSpec {
        name: name.into(),
        description,
        parameters: json!({
            "type": "object",
            "additionalProperties": false,
            "required": ["from"],
            "properties": {
                "from": {
                    "type": "array",
                    "minItems": 1,
                    "items": {"type": "string"},
                    "description": "The parts to start from, by name."
                },
                "enough": {
                    "type": "integer", "minimum": 0,
                    "description": "How little may be left in a part for it to be let be. \
                                    Higher goes down less far and costs less."
                },
                "parts": {
                    "type": "integer", "minimum": 1,
                    "description": "How many parts may be settled at most."
                },
                "steps": {"type": "integer", "minimum": 1},
                "seed": {"type": "integer", "minimum": 0}
            }
        }),
        // A descent settles into the thing: never two at once.
        parallel_safe: false,
    }
}

/// A descent over a thing the host holds.
pub struct DescentTool<S: Named> {
    thing: Rc<RefCell<S>>,
    name: String,
    limits: Limits,
    note: Option<String>,
}

impl<S: Named> DescentTool<S> {
    /// Over the thing the host holds. The host keeps it: a descent settles into it.
    pub fn over(thing: Rc<RefCell<S>>) -> Self {
        Self {
            thing,
            name: TOOL.into(),
            limits: Limits::default(),
            note: None,
        }
    }

    /// Under another name.
    pub fn named(mut self, name: impl Into<String>) -> Self {
        self.name = name.into();
        self
    }

    /// What a call may spend at most. A call asking for more gets these.
    pub fn within(mut self, limits: Limits) -> Self {
        self.limits = limits;
        self
    }

    /// A word of the host's own, added to what the model reads.
    pub fn noting(mut self, note: impl Into<String>) -> Self {
        self.note = Some(note.into());
        self
    }

    /// What the call asks for, never more than the host allows.
    fn asked(&self, arguments: &Value) -> Limits {
        let whole = |key: &str| arguments.get(key).and_then(Value::as_u64);
        Limits {
            seed: whole("seed").unwrap_or(self.limits.seed),
            each: self.limits.each,
            steps: whole("steps").map_or(self.limits.steps, |s| s.min(self.limits.steps)),
            parts: whole("parts")
                .map_or(self.limits.parts, |p| (p as usize).min(self.limits.parts)),
            // Going down further than the host allows is what costs; stopping sooner is free.
            enough: whole("enough")
                .and_then(|e| i64::try_from(e).ok())
                .map_or(self.limits.enough, |e| e.max(self.limits.enough)),
        }
    }

    pub fn run(&self, arguments: &Value) -> Outcome {
        let mut thing = self.thing.borrow_mut();
        let known = thing.tops();
        let offered = || {
            if known.is_empty() {
                "this thing offers nothing to start from".to_string()
            } else {
                format!("start from one of: {}", known.join(", "))
            }
        };
        let nowhere = || {
            let text = format!(
                "{}: say where to start, in \"from\" — {}.",
                self.name,
                offered()
            );
            Outcome::invalid_arguments(text, "no part to start from")
        };
        let Some(from) = arguments.get("from").and_then(Value::as_array) else {
            return nowhere();
        };
        if from.is_empty() {
            return nowhere();
        }
        let mut tops = Vec::with_capacity(from.len());
        for name in from {
            let Some(name) = name.as_str() else {
                let text = format!("{}: a part is named by a string.", self.name);
                return Outcome::invalid_arguments(text, "part not a name");
            };
            let Some((part, left)) = thing.named(name) else {
                let text = format!("{}: no part is called {name} — {}.", self.name, offered());
                return Outcome::invalid_arguments(text, "no such part");
            };
            tops.push(Below {
                part,
                left,
                because: Vec::new(),
            });
        }
        let limits = self.asked(arguments);
        let named: Vec<&str> = from.iter().filter_map(Value::as_str).collect();
        match descend(&mut *thing, tops, limits) {
            Ok(done) => Outcome::ok(said(&named, &done)).with_structured(structured(&done)),
            Err(Refusal::Invalid) => {
                let text = format!(
                    "{}: this thing asked something that makes no sense, or blamed a choice it \
                     did not make. Nothing was settled.",
                    self.name
                );
                Outcome::failed(text, "thing unsound")
            }
            Err(why) => {
                let why_said = match why {
                    Refusal::Impossible => "nothing fills it",
                    Refusal::Exhausted => {
                        "every choice at the top was refused by something below it"
                    }
                    _ => "the work allowed ran out before an answer",
                };
                let text = format!(
                    "NOT DESCENDED from {}: {why_said}. It is as it was before this call.",
                    named.join(", "),
                );
                let why = match why {
                    Refusal::Impossible => "impossible",
                    Refusal::Exhausted => "exhausted",
                    _ => "unknown",
                };
                Outcome::ok(text).with_structured(json!({"descended": false, "why": why}))
            }
        }
    }
}

/// What a descent came to, in words.
fn said(from: &[&str], done: &Descended) -> String {
    let mut text = format!("DESCENDED from {}.", from.join(", "));
    let (mut open, mut cut) = (0, 0);
    for (n, s) in done.scales.iter().enumerate() {
        open += s.parts - s.proved;
        cut += s.cut;
        text.push_str(&format!(
            "\nscale {n}: {} part(s), {} proved the best, {} taken, worth {} of at most {}",
            s.parts, s.proved, s.taken, s.worth, s.most
        ));
        if s.let_be > 0 {
            text.push_str(&format!(
                "; {} let be, {} left in them",
                s.let_be, s.let_be_left
            ));
        }
        if s.cut > 0 {
            text.push_str(&format!("; {} CUT, {} left in them", s.cut, s.cut_left));
        }
        text.push('.');
    }
    if done.returned > 0 {
        text.push_str(&format!(
            "\nIt came back up {} time(s): a part below refused what was chosen above it.",
            done.returned
        ));
    }
    text.push_str(&format!("\n{} step(s) of search.", done.steps));
    if open > 0 {
        text.push_str(&format!(
            "\nNOT PROVED: {open} part(s) have an answer that nothing shows is the best there is."
        ));
    }
    if cut > 0 {
        text.push_str(
            "\nCUT: the work allowed ran out, and those parts were not looked into at all. \
             What they hold is in none of the worths above.",
        );
    }
    text
}

fn structured(done: &Descended) -> Value {
    json!({
        "descended": true,
        "returned": done.returned,
        "steps": done.steps,
        "scales": done.scales.iter().map(|s| json!({
            "parts": s.parts, "proved": s.proved, "taken": s.taken,
            "worth": s.worth, "most": s.most,
            "let_be": s.let_be, "let_be_left": s.let_be_left,
            "cut": s.cut, "cut_left": s.cut_left,
        })).collect::<Vec<_>>(),
    })
}

#[async_trait(?Send)]
impl<S: Named> Toolbox for DescentTool<S> {
    fn specs(&self) -> Vec<ToolSpec> {
        let tops = self.thing.borrow_mut().tops();
        vec![described(&self.name, &tops, self.note.as_deref())]
    }

    fn declarations(&self) -> Vec<Declaration> {
        // A descent settles what it answers into the thing.
        vec![Declaration::writes(self.name.clone())]
    }

    async fn call(&self, call: &ToolCall) -> Outcome {
        if call.name != self.name {
            return Outcome::refused(
                format!("this toolbox only has {}", self.name),
                "unknown tool",
            );
        }
        self.run(&call.arguments)
    }
}
