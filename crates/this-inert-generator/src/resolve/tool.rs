//! `resolve_claims`, the tool as a harness sees it: free, or bound to a host's theory.
use super::*;
use async_trait::async_trait;
use serde_json::json;
use std::rc::Rc;
use this_harness::{Declaration, Outcome, ToolCall, ToolSpec, Toolbox};

/// The tool's name, as the model calls it, unless the host gives it another
/// ([`ResolveTool::named`]).
pub const TOOL: &str = "resolve_claims";

fn literals(description: &str) -> Value {
    json!({"type": "array", "items": {"type": "string"}, "description": description})
}

fn described(name: &str, bound: bool, note: Option<&str>) -> ToolSpec {
    let mut description: String = "Check a line of reasoning exactly instead of trusting it: \
        do these statements hold together, what follows from them, why, and what to give up \
        when they conflict. Claims are names that are true or false (no need to declare \
        them); choices take exactly one of their values. A literal is \"claim\", \"!claim\" \
        (false), \"choice=value\" or \"!choice=value\". \"assumed\" is held until it conflicts. \
        Rules: if with then (all hold) or then_any (one holds), never (not all together), \
        any (at least one), at_most / at_least / exactly with of. The answer says \
        CONSISTENT, or CONFLICT with the few statements and rules that cannot all hold and \
        a REPAIR (what to give up), or CONTRADICTION when what is known is \
        itself impossible; then what is CERTAIN (follows from what is known) and what is \
        EXPECTED (follows once the assumptions hold) or, in a conflict, what follows AFTER \
        THE REPAIR. \"why\" explains a literal: FOLLOWS, \
        RULED OUT or OPEN, from which statements and rules, and which of them it cannot do \
        without. \"what_if\" takes literals as true for this call, to see what would \
        follow. \"repairs\": 3 lists up to three ways out of a conflict: the \
        candidate causes of a failure, when each assumption says that a step worked. \
        Everything reported as proved is checked; it is proved of what was stated, so a \
        wrong rule gives a wrong conclusion. Use it to check a plan or a memory for \
        contradictions, to find which belief to drop, to diagnose, to see what a fact \
        entails. A locked door: {\"known\": [\"door_locked\", \"!has_key\"], \"assumed\": \
        [\"can_enter\"], \"rules\": [{\"name\": \"needs key\", \"if\": [\"door_locked\", \
        \"can_enter\"], \"then\": [\"has_key\"]}], \"why\": [\"can_enter\"]}"
        .into();
    if bound {
        description.push_str(&format!(
            " This tool already holds what its host knows and its rules. Your \"known\" \
             statements and rules are assumptions with trust {MAX_TRUST} unless a rule \
             specifies another trust. A new choice needs at least two values. Use \"what_if\" \
             to suppose something. Repairs minimize the host's lost trust first, then yours."
        ));
    } else {
        description.push_str(
            " What you state as \"known\" is never given up. Rules are firm unless you \
             specify a trust. Repairs minimize the sum of the trusts given up.",
        );
    }
    if let Some(note) = note {
        description.push(' ');
        description.push_str(note);
    }
    let known = if bound {
        format!("held as assumptions with trust {MAX_TRUST}")
    } else {
        "what is certain: never given up".into()
    };
    let rule_trust = if bound {
        format!("what giving up the rule costs, {MAX_TRUST} when absent")
    } else {
        "what giving up the rule costs, firm when absent".into()
    };
    let repairs = if bound {
        "how many repairs to list, minimizing lost host trust first, then lost call trust"
    } else {
        "how many ways out of a conflict to list, cheapest first"
    };
    let count = json!({"type": "integer", "minimum": 0});
    let trust = json!({
        "type": "integer", "minimum": 1, "maximum": MAX_TRUST,
        "description": "what giving it up costs; 1 when absent"
    });
    ToolSpec {
        name: name.into(),
        description,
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
                            "values": {
                                "type": "array", "items": {"type": "string"},
                                "minItems": min_choice_values(bound), "maxItems": MAX_VALUES,
                                "uniqueItems": true
                            }
                        }
                    }
                },
                "known": literals(&known),
                "assumed": {
                    "type": "array",
                    "description": "what is held until it conflicts: literals, or \
                        {\"claim\": \"guard_asleep\", \"trust\": 3}",
                    "items": {
                        "anyOf": [
                            {"type": "string"},
                            {
                                "type": "object",
                                "additionalProperties": false,
                                "required": ["claim"],
                                "properties": {"claim": {"type": "string"}, "trust": trust.clone()}
                            }
                        ]
                    }
                },
                "rules": {
                    "type": "array",
                    "items": {
                        "type": "object",
                        "additionalProperties": false,
                        "properties": {
                            "name": {"type": "string", "description": "a short name, used in the answer"},
                            "trust": {
                                "type": "integer", "minimum": 1, "maximum": MAX_TRUST,
                                "description": rule_trust
                            },
                            "if": literals("when all of these hold…"),
                            "then": literals("…all of these hold"),
                            "then_any": literals("…at least one of these holds"),
                            "never": literals("these never all hold together"),
                            "any": literals("at least one of these holds"),
                            "at_most": count.clone(),
                            "at_least": count.clone(),
                            "exactly": count,
                            "of": literals("the literals at_most / at_least / exactly count")
                        }
                    }
                },
                "what_if": literals("taken as true for this call: what would follow"),
                "why": literals("literals to explain: follows, ruled out or open, and from what"),
                "repairs": {
                    "type": "integer", "minimum": 1, "maximum": MAX_REPAIRS,
                    "description": repairs
                },
                "consequences": {
                    "type": "boolean",
                    "description": "false to skip the lists of what is certain and expected"
                }
            }
        }),
        parallel_safe: false,
    }
}

/// The free tool, for a host that lists its own specs.
pub fn spec() -> ToolSpec {
    described(TOOL, false, None)
}

fn answered(theory: &mut Theory, arguments: &Value, limits: Limits, tool: &str) -> Outcome {
    match theory.extend(arguments) {
        Err(e) => Outcome::invalid_arguments(format!("{tool}: {e}"), "invalid claims"),
        Ok(query) => {
            let answer = theory.resolve(&query, limits);
            Outcome::ok(answer.text(theory)).with_structured(answer.json(theory))
        }
    }
}

/// Read the arguments of a `resolve_claims` call and answer them, for a host that
/// dispatches tool calls itself.
pub fn run(arguments: &Value) -> Outcome {
    answered(&mut Theory::new(), arguments, Limits::DEFAULT, TOOL)
}

/// `resolve_claims` as a toolbox of its own.
///
/// [`ResolveTool::new`] is the free tool: the call states everything, and what it calls
/// known is known. [`ResolveTool::over`] binds the tool to a host's theory — the rules of a
/// world, what a character has seen, the facts of a graph: the call reasons on top of it and
/// cannot add to what is certain. [`ResolveTool::over_live`] reads the host's theory anew
/// at each call, for a world that moves between two calls. A call changes nothing: the
/// host's theory is read, the call's additions last one call.
#[derive(Clone)]
pub struct ResolveTool {
    name: String,
    base: Option<Rc<dyn Fn() -> Theory>>,
    limits: Limits,
    note: Option<String>,
}

impl std::fmt::Debug for ResolveTool {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ResolveTool")
            .field("name", &self.name)
            .field("bound", &self.base.is_some())
            .field("limits", &self.limits)
            .field("note", &self.note)
            .finish()
    }
}

impl Default for ResolveTool {
    fn default() -> Self {
        Self::new()
    }
}

impl ResolveTool {
    pub fn new() -> Self {
        ResolveTool {
            name: TOOL.into(),
            base: None,
            limits: Limits::DEFAULT,
            note: None,
        }
    }

    /// The tool over a host's theory. A call's known facts and rules are assumptions.
    /// Their trust defaults to [`MAX_TRUST`]. Rules may specify a lower trust.
    /// Certainty follows from the host and the call's `what_if` suppositions.
    pub fn over(host: Theory) -> Self {
        Self::over_live(move || host.clone())
    }

    /// As [`ResolveTool::over`], the host's theory being asked for at each call: what the
    /// host knows now, not what it knew when the tool was made.
    pub fn over_live(host: impl Fn() -> Theory + 'static) -> Self {
        ResolveTool {
            base: Some(Rc::new(host)),
            ..Self::new()
        }
    }

    /// Another name for the tool: two bound tools in one harness need two.
    pub fn named(mut self, name: impl Into<String>) -> Self {
        self.name = name.into();
        self
    }

    /// What a call may spend ([`Limits::QUICK`] for a call made often and for little).
    pub fn with_limits(mut self, limits: Limits) -> Self {
        self.limits = limits;
        self
    }

    /// A sentence added to the description the model reads: what the host's theory is
    /// about, and the names it uses.
    pub fn with_note(mut self, note: impl Into<String>) -> Self {
        self.note = Some(note.into());
        self
    }

    /// Answer one call without a harness.
    pub fn run(&self, arguments: &Value) -> Outcome {
        let mut theory = match &self.base {
            None => Theory::new(),
            Some(host) => {
                let mut theory = host();
                theory.begin_guarded_call();
                theory
            }
        };
        answered(&mut theory, arguments, self.limits, &self.name)
    }
}

#[async_trait(?Send)]
impl Toolbox for ResolveTool {
    fn specs(&self) -> Vec<ToolSpec> {
        vec![described(
            &self.name,
            self.base.is_some(),
            self.note.as_deref(),
        )]
    }

    fn declarations(&self) -> Vec<Declaration> {
        vec![Declaration::reads(self.name.clone())]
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
