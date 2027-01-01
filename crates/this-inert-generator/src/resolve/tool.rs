//! `resolve_claims`, the tool as a harness sees it: free, or bound to a host's theory.
use super::audit::renumber;
use super::focus::{Certainty, Parts, Reach};
use super::*;
use async_trait::async_trait;
use serde_json::json;
use std::cell::RefCell;
use std::collections::BTreeSet;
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
    base: Option<Base>,
    limits: Limits,
    note: Option<String>,
    whole: bool,
    /// What of the host is certain, and links nothing, where its theory is cut into parts
    /// ([`Parts::cut`]).
    certainty: Certainty,
    /// The host's theory as last seen, and what is known of it.
    seen: Rc<RefCell<Option<Seen>>>,
}

#[derive(Clone)]
enum Base {
    Fixed(Rc<Theory>),
    Live(Rc<dyn Fn() -> Theory>),
    Reach(Rc<Reaching>),
}

/// From the names a call mentions, and those among them it asks about, the part of the
/// host they reach.
type Reaching = dyn Fn(&BTreeSet<String>, &BTreeSet<String>) -> Result<Theory, String>;

struct Seen {
    host: Rc<Theory>,
    parts: Parts,
    /// What is known of each part on its own, once looked for. Over a live host it is
    /// carried from one theory to the next ([`ResolveTool::carried`]); a host that is
    /// another one at every call is not looked into.
    rest: Option<Rest>,
}

#[cfg(test)]
thread_local! {
    /// How many parts were read to know whether they hold together, for the tests.
    pub(super) static PARTS_READ: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    /// How many parts of a live host were compared with those of the theory before.
    pub(super) static PARTS_COMPARED: std::cell::Cell<usize> =
        const { std::cell::Cell::new(0) };
}

/// The parts of a host that were not found to hold together on their own.
#[derive(Default)]
struct Rest {
    /// Proved not to hold together.
    torn: BTreeSet<u32>,
    /// Not settled within the limits: nothing is known of them.
    open: BTreeSet<u32>,
}

impl std::fmt::Debug for ResolveTool {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ResolveTool")
            .field("name", &self.name)
            .field("bound", &self.base.is_some())
            .field("limits", &self.limits)
            .field("note", &self.note)
            .field("whole", &self.whole)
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
            whole: false,
            certainty: Certainty::Given,
            seen: Rc::default(),
        }
    }

    /// The tool over a host's theory. A call's known facts and rules are assumptions.
    /// Their trust defaults to [`MAX_TRUST`]. Rules may specify a lower trust.
    /// Certainty follows from the host and the call's `what_if` suppositions.
    ///
    /// A call is answered on the parts of the host its names reach, when the host holds
    /// together on its own: see [`ResolveTool::whole`].
    pub fn over(host: Theory) -> Self {
        ResolveTool {
            base: Some(Base::Fixed(Rc::new(host))),
            ..Self::new()
        }
    }

    /// As [`ResolveTool::over`], the host's theory being asked for at each call: what the
    /// host knows now, not what it knew when the tool was made.
    pub fn over_live(host: impl Fn() -> Theory + 'static) -> Self {
        ResolveTool {
            base: Some(Base::Live(Rc::new(host))),
            ..Self::new()
        }
    }

    /// The tool over a host that hands out its theory by parts, for one too large to read
    /// at each call. The host is given the names a call [mentions](super::mentioned)
    /// and returns the statements and rules that a chain of
    /// shared claims or choices links to them. All of them: a graph store finds them by
    /// following its edges from the named nodes. The call is answered on that, as
    /// [`ResolveTool::over`] answers on the parts it cuts itself; the tool cannot know what
    /// the host left out. An `id` of the answer is a place in the theory handed over.
    ///
    /// A host that cannot read its store says why: the call fails with those words.
    pub fn over_reach(
        host: impl Fn(&BTreeSet<String>) -> Result<Theory, String> + 'static,
    ) -> Self {
        Self::over_reach_for(move |names, _| host(names))
    }

    /// [`ResolveTool::over_reach`] for a host that cuts its theory where it holds a claim
    /// as known: such a claim links nothing, so a call about a claim that cites it needs
    /// only the statement that holds it as known, not everything else that cites it. The
    /// host is given the names a call mentions and, among them, those it asks about
    /// ([`asked`](super::asked)): of a claim held as known that is asked about, it hands
    /// over everything that names it. Where it leaves out something that names a claim it
    /// hands over as known, it says so ([`Theory::named_elsewhere`]).
    ///
    /// A host may cut likewise at a claim that its firm rules give from what it holds as
    /// known, as [`ResolveTool::over`] does: it hands such a claim over with the statements
    /// and rules it follows from, says so in the same way, and, of one that is asked
    /// about, hands over everything that names it or names a claim that follows from it.
    pub fn over_reach_for(
        host: impl Fn(&BTreeSet<String>, &BTreeSet<String>) -> Result<Theory, String> + 'static,
    ) -> Self {
        ResolveTool {
            base: Some(Base::Reach(Rc::new(host))),
            ..Self::new()
        }
    }

    /// The tool over a store of claims: [`ResolveTool::over_reach`] with the part of the
    /// graph a call's names reach ([`graph::theory_around`]), read by following its edges.
    ///
    /// A claim the store holds as known ends the chain of edges: a call about a claim that
    /// cites it is read with it, and not with everything else that cites it. A call that
    /// asks why of such a claim ([`super::asked`]) is read with all that names it.
    pub fn over_graph<G: graph::Graph + 'static>(graph: G) -> Self {
        Self::over_reach_for(move |names, asked| Ok(graph::theory_for(&graph, names, asked)?.0))
    }

    /// Reason on the whole host at every call, and list what follows anywhere in it.
    ///
    /// [`Self::over_reach`] and [`Self::over_graph`] have no whole-host reader.
    /// Their calls fail explicitly if this setting is requested or the call asks
    /// about the entire host without stating or naming anything.
    ///
    /// Without this, a bound call is answered on the statements and rules of the host that
    /// a chain of shared claims or choices links to what the call names, as if they were the
    /// whole host: nothing else in it can bear on the call. The work of a call then follows
    /// what the call is about and not the size of the host. The answer says how much of the
    /// host it read, and lists what follows in those parts only.
    ///
    /// Two calls are read on the whole host all the same: one that names nothing of the
    /// host and states nothing, which asks what the host holds; and any call over a host
    /// one of whose rules names no claim and no choice (a count over an empty list), since
    /// that rule is in no part.
    ///
    /// A claim the host holds as known, one way only, links nothing: it is the same in
    /// every scenario, so two rules that name it are not linked by it, and each is read
    /// with the statement that holds it as known. A fact many claims rest on does not make
    /// one part of them. A call that asks why of such a claim ([`super::asked`]) is read
    /// with every part that names it; one that only cites it, in a rule of its own or in
    /// what it states, with the claim alone. What else in the host gives such a claim is
    /// then not read: of the statement that holds it, an answer does not say that a
    /// consequence cannot do without it, but that this was not looked into, and the scope
    /// says how many such claims there are.
    ///
    /// When the host holds together on its own, that is the answer on the whole host: same
    /// status, same repairs in the same order, same consequences and verdicts, each
    /// statement at its place in the host. The conflict shown is one of the whole host,
    /// the same unless the whole host explains a claim held as known by what else gives it.
    /// When it does not, the whole host's answer is about the first conflict found anywhere
    /// in it; this one is about what the call names, and says how many other parts of the
    /// host do not hold together. Whether the rest holds is looked for once per theory: at
    /// the first call over a fixed host, the second time the same theory comes over a live
    /// one. A live host that moves is then followed: a part that is word for word a part
    /// of the theory before is what it was found to be, and only the parts that changed are
    /// read. That also begins when the theory before was not looked into but half of its
    /// parts at least are still there; a host that is another one at every call is left
    /// alone, and its answers say that the rest was not looked into.
    pub fn whole(mut self) -> Self {
        self.whole = true;
        self
    }

    /// Another name for the tool: two bound tools in one harness need two.
    pub fn named(mut self, name: impl Into<String>) -> Self {
        self.name = name.into();
        self
    }

    /// Cuts the host as a store read by its edges is ([`ResolveTool::over_graph`]): at the
    /// claims it states as known, and at those that do not hold because of them. A claim
    /// that what is known needs is certain as well and ends no chain of edges: to find that
    /// it is, all that rests on it would have to be read. A host that is answered both ways
    /// is then answered on the same parts. The audit that goes with it is
    /// [`AuditTool::cut_as_read_by_edges`].
    pub fn cut_as_read_by_edges(mut self) -> Self {
        self.certainty = Certainty::Falls;
        self.seen = Rc::default();
        self
    }

    /// What cutting only at what is stated would cost: for the measures.
    #[cfg(test)]
    pub(super) fn cut_at_what_is_stated(mut self) -> Self {
        self.certainty = Certainty::Stated;
        self.seen = Rc::default();
        self
    }

    /// What a call may spend ([`Limits::QUICK`] for a call made often and for little).
    pub fn with_limits(mut self, limits: Limits) -> Self {
        self.limits = limits;
        // What was found of the host's parts was found within the former limits.
        self.seen = Rc::default();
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
        let Some(base) = &self.base else {
            return answered(&mut Theory::new(), arguments, self.limits, &self.name);
        };
        let host = match base {
            Base::Fixed(host) => host.clone(),
            Base::Live(host) => Rc::new(host()),
            Base::Reach(host) => {
                let unavailable = || {
                    let text = format!(
                        "{}: this host can only return named parts. A whole read requires over or over_live.",
                        self.name
                    );
                    Outcome::failed(text, "whole host unavailable")
                };
                if self.whole {
                    return unavailable();
                }
                let names = mentioned(arguments);
                let mut theory = match host(&names, &super::asked(arguments)) {
                    Ok(theory) => theory,
                    Err(why) => {
                        let text = format!("{}: the host could not be read: {why}", self.name);
                        return Outcome::failed(text, "host unreadable");
                    }
                };
                let before = theory.sizes();
                let handed = before.2;
                theory.begin_guarded_call();
                let mut outcome = answered(&mut theory, arguments, self.limits, &self.name);
                if let Some(fields) = outcome.structured.as_mut().and_then(Value::as_object_mut) {
                    // Preserve invalid-argument diagnostics and calls that state
                    // a literal-free rule of their own.
                    if names.is_empty() && theory.sizes() == before {
                        return unavailable();
                    }
                    outcome.text.push_str(&format!(
                        "\nSCOPE: read the {handed} statements and rules the host handed over \
                         for the names of this call. The rest of the host was not looked into."
                    ));
                    let mut scope =
                        json!({"read": handed, "of": null, "rest": "unexamined", "torn": null});
                    cut_at_known(&theory, &mut outcome.text, &mut scope);
                    fields.insert("scope".into(), scope);
                }
                return outcome;
            }
        };
        if !self.whole {
            if let Some(outcome) =
                self.on_its_parts(&host, matches!(base, Base::Fixed(_)), arguments)
            {
                return outcome;
            }
        }
        let mut theory = Theory::clone(&host);
        theory.begin_guarded_call();
        answered(&mut theory, arguments, self.limits, &self.name)
    }

    /// The call answered on the parts of the host it names; `None` when the whole host has
    /// to be read for it.
    fn on_its_parts(&self, host: &Rc<Theory>, fixed: bool, arguments: &Value) -> Option<Outcome> {
        let mut seen = self.seen.borrow_mut();
        let again = seen.as_ref().is_some_and(|s| s.host.same_as(host));
        if !again {
            let parts = Parts::cut(host, self.certainty);
            // A live host that moved: what was found of the theory before is carried over.
            let rest = match seen.as_ref() {
                Some(before) if !fixed && !parts.loose() && !before.parts.loose() => {
                    self.carried(before, host, &parts)
                }
                _ => None,
            };
            *seen = Some(Seen {
                host: host.clone(),
                parts,
                rest,
            });
        }
        let seen = seen.as_mut()?;
        // A rule that is in no part would be left out of every reading by parts.
        if seen.parts.loose() {
            return None;
        }
        if seen.rest.is_none() && (fixed || again) {
            seen.rest = Some(self.rest(host, &seen.parts));
        }
        let (names, asked) = (mentioned(arguments), asked(arguments));
        let named = seen.parts.named(host, &names, &asked);
        // What the call mentions that is certain comes as certain, alone.
        let cited = seen.parts.settled_among(host, &names);
        // And what it asks of such a claim comes with all that could give it.
        let more = seen.parts.asked_of(host, &asked);
        let Reach { mut theory, items } = seen.parts.take_with(host, &named, &cited, &more)?;
        let (claims, choices, kept) = theory.sizes();
        theory.begin_guarded_call();
        // A refusal is worded on the whole host, where every name is.
        let query = theory.extend(arguments).ok()?;
        if theory.redeclares(host, claims, choices) {
            return None;
        }
        // A call that names nothing of the host and states nothing asks what the host
        // holds: that is a question on the whole host.
        if named.is_empty() && theory.sizes() == (claims, choices, kept) {
            return None;
        }
        let answer = theory.resolve(&query, self.limits);
        let (mut text, mut json) = (answer.text(&theory), answer.json(&theory));
        let all = host.sizes().2;
        // An item is called by its place in the host's theory, the call's after the host's.
        renumber(&mut json, &|id| match items.get(id) {
            Some(&at) => at as usize,
            None => all + (id - kept),
        });
        if kept < all {
            // Counted from what the call names, not from the parts of the host: a host may
            // have as many parts that do not hold as it has claims.
            let elsewhere = |parts: &BTreeSet<u32>| {
                parts.len() - named.iter().filter(|part| parts.contains(part)).count()
            };
            let found = seen
                .rest
                .as_ref()
                .map(|rest| (elsewhere(&rest.torn), elsewhere(&rest.open)));
            const UNLISTED: &str = "The rest cannot bear on it; what follows there is not listed.";
            let unsettled = |open: usize| {
                format!(
                    "{open} of the host's parts were not settled within this call's limits: \
                     whether they hold together is not known."
                )
            };
            let (rest, state) = match found {
                None => (
                    "The rest cannot bear on it and was not looked into; what follows there \
                     is not listed."
                        .to_string(),
                    "unexamined",
                ),
                Some((0, 0)) => (
                    "The rest holds together on its own and cannot bear on it; what follows \
                     there is not listed."
                        .to_string(),
                    "holds",
                ),
                Some((0, open)) => (
                    format!("{UNLISTED} Elsewhere, {}", unsettled(open)),
                    "unsettled",
                ),
                Some((torn, open)) => {
                    let mut rest = format!(
                        "{UNLISTED} Elsewhere, {torn} of the host's parts do not hold together \
                         on their own: a call that names them shows why."
                    );
                    if open > 0 {
                        rest.push_str(&format!(" And {}", unsettled(open)));
                    }
                    (rest, "torn")
                }
            };
            text.push_str(&format!(
                "\nSCOPE: read {kept} of the host's {all} statements and rules, the ones linked \
                 to what this call names. {rest}"
            ));
            if let Some(fields) = json.as_object_mut() {
                let torn = found.map(|(torn, _)| torn);
                let mut scope = json!({"read": kept, "of": all, "rest": state, "torn": torn});
                // Named only when there is one: a part the limits did not settle.
                if let Some((_, open @ 1..)) = found {
                    scope["unsettled"] = json!(open);
                }
                cut_at_known(&theory, &mut text, &mut scope);
                fields.insert("scope".into(), scope);
            }
        }
        Some(Outcome::ok(text).with_structured(json))
    }

    /// What is known of the rest of a live host that moved since the theory seen `before`.
    /// A part that is word for word a part of that theory ([`Parts::same_in`]) is what it
    /// was found to be; the others are read. Nothing when the theory before was not looked
    /// into and fewer than half of its parts are still there: a host that is another one
    /// at every call is left alone.
    fn carried(&self, before: &Seen, host: &Theory, parts: &Parts) -> Option<Rest> {
        let mut rest = Rest::default();
        let mut changed = BTreeSet::new();
        let stated = parts.stated().count();
        for part in parts.stated() {
            #[cfg(test)]
            PARTS_COMPARED.with(|compared| compared.set(compared.get() + 1));
            match parts.same_in(host, part, &before.parts, &before.host) {
                Some(there) => {
                    if let Some(found) = &before.rest {
                        if found.torn.contains(&there) {
                            rest.torn.insert(part);
                        } else if found.open.contains(&there) {
                            rest.open.insert(part);
                        }
                    }
                }
                None => {
                    changed.insert(part);
                    // Another host altogether, and nothing known of the one before: it
                    // is not compared any further.
                    if before.rest.is_none() && changed.len() * 2 > stated {
                        return None;
                    }
                }
            }
        }
        match before.rest {
            Some(_) => self.read(host, parts, Some(&changed), &mut rest),
            None if stated > 0 => self.read(host, parts, None, &mut rest),
            None => return None,
        }
        Some(rest)
    }

    /// The parts of the host that do not hold together on their own, and the ones the
    /// limits did not settle.
    fn rest(&self, host: &Theory, parts: &Parts) -> Rest {
        let mut rest = Rest::default();
        self.read(host, parts, None, &mut rest);
        rest
    }

    /// Read the parts `only`, or every part: one engine over all of them finds the ones
    /// that do not hold together, and what it leaves unsettled is read part by part, each
    /// on its own.
    fn read(&self, host: &Theory, parts: &Parts, only: Option<&BTreeSet<u32>>, rest: &mut Rest) {
        #[cfg(test)]
        PARTS_READ
            .with(|read| read.set(read.get() + only.map_or(parts.stated().count(), BTreeSet::len)));
        let judged = parts.judge(host, only, self.limits);
        rest.torn.extend(judged.torn);
        rest.open.extend(judged.open);
    }
}

/// What an answer says of the claims it read as known and that something of the host which
/// was not read may give as well ([`Theory::named_elsewhere`]): how many, and how to read it.
fn cut_at_known(theory: &Theory, text: &mut String, scope: &mut Value) {
    let cut = theory.known_named_elsewhere();
    if cut == 0 {
        return;
    }
    let claims = if cut == 1 { "claim" } else { "claims" };
    text.push_str(&format!(
        " {cut} {claims} read here as known may also be given by something of the host that \
         was not read: \"why\" of such a claim reads it."
    ));
    scope["known_named_elsewhere"] = json!(cut);
}

/// The audit tool's name, as the model calls it, unless the host gives it another
/// ([`AuditTool::named`]).
pub const AUDIT_TOOL: &str = "audit_claims";
/// `audit_claims` as a toolbox of its own: where what the host holds does not hold
/// together ([`Theory::audit`]). `resolve_claims` answers a question on what the question
/// names and says little of the rest; this reads all of the host's theory once, and shows
/// each part that does not hold together with what it would take to mend it.
///
/// The host hands its theory over at each call. A call changes nothing.
#[derive(Clone)]
pub struct AuditTool {
    name: String,
    host: Rc<dyn Fn() -> Result<Theory, String>>,
    limits: Limits,
    /// Whether the host is cut only at what it states as known.
    by_edges: bool,
}

impl AuditTool {
    /// Over a theory that does not move.
    pub fn over(host: Theory) -> Self {
        Self::over_live(move || Ok(host.clone()))
    }

    /// Over a theory the host reads anew at each call: a store, a world that moves. A host
    /// that cannot hand it over says why, and the call fails with that.
    pub fn over_live(host: impl Fn() -> Result<Theory, String> + 'static) -> Self {
        AuditTool {
            name: AUDIT_TOOL.into(),
            host: Rc::new(host),
            limits: Limits::DEFAULT,
            by_edges: false,
        }
    }

    /// The name the model calls it by.
    pub fn named(mut self, name: impl Into<String>) -> Self {
        self.name = name.into();
        self
    }

    /// Cuts the host as reading a store by its edges does
    /// ([`Theory::audit_as_read_by_edges`]): for a store whose calls are answered that way
    /// ([`ResolveTool::over_graph`]). A part this names is then one a call reads.
    pub fn cut_as_read_by_edges(mut self) -> Self {
        self.by_edges = true;
        self
    }

    /// The limits of one call: the whole audit is within them.
    pub fn with_limits(mut self, limits: Limits) -> Self {
        self.limits = limits;
        self
    }

    /// Read the arguments of a call and answer it, for a host that dispatches tool calls
    /// itself.
    pub fn run(&self, arguments: &Value) -> Outcome {
        let show = match super::audit_shown(arguments) {
            Ok(show) => show,
            Err(why) => {
                let text = format!("{}: {why}", self.name);
                return Outcome::invalid_arguments(text, "invalid audit");
            }
        };
        match (self.host)() {
            Err(e) => Outcome::failed(
                format!("{}: the host could not be read: {e}", self.name),
                "host unreadable",
            ),
            Ok(host) => {
                let audit = match self.by_edges {
                    true => host.audit_as_read_by_edges(self.limits, show),
                    false => host.audit(self.limits, show),
                };
                Outcome::ok(audit.text()).with_structured(audit.json())
            }
        }
    }
}

impl std::fmt::Debug for AuditTool {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AuditTool")
            .field("name", &self.name)
            .finish()
    }
}

#[async_trait(?Send)]
impl Toolbox for AuditTool {
    fn specs(&self) -> Vec<ToolSpec> {
        vec![ToolSpec {
            name: self.name.clone(),
            description: "Read all of what the host holds and say where it does not hold \
                together. What the host holds falls into parts that share nothing but what \
                is held as known; nothing in one bears on another. Returns how many parts \
                there are and how many do not hold together, and for the first of those \
                the conflict (statements that cannot all hold) and the cheapest way out \
                (what to give up), as resolve_claims would for a call that names that part \
                alone; the others are counted and a claim of each is named. This costs a \
                reading of everything the host holds: ask it to know the state of the \
                whole, not before each question."
                .into(),
            parameters: super::audit_parameters(),
            parallel_safe: false,
        }]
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
