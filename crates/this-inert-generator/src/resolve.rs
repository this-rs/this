//! What is known, what is only assumed, and the rules between them: whether they hold
//! together, what follows, and what to give up when they do not.
//!
//! A *claim* is a name that is true or false; a *choice* takes exactly one of its listed
//! values. A theory states some of them as **known** (never given up), some as **assumed**
//! (held until they conflict, each with a trust), and **rules** that relate them: `if` with
//! `then` or `then_any`, `never` (not all together), `any`, `at_most`, `at_least`, `exactly`.
//! Only guarded calls give a rule a default trust. This is the shape of a graph of
//! claims: a node is a claim, an edge is a rule ([`Theory::implies`], [`Theory::excludes`]),
//! and a justification with several premises is an `if` with several literals.
//!
//! [`Theory::resolve`] answers, in this order:
//! - **contradiction**: what is known and the firm rules cannot hold together. Nothing
//!   assumed is to blame, and nothing else is reported, since anything would follow;
//! - **conflict**: the assumptions cannot all be kept. The answer names a set of statements
//!   and rules that cannot hold together, none of which can be dropped, and the **repairs**:
//!   what to give up in order of lost trust. Guarded calls minimize the host's loss
//!   first and the call's loss second. These are the diagnoses of the conflict;
//! - **consistent**: one scenario satisfies everything;
//! - what is **certain** (follows from what is known and the firm rules alone), what is
//!   **expected** (follows once the assumptions hold as well) and, when they conflict, what
//!   follows once the first repair is made;
//! - for each literal of [`Query::why`]: whether it follows, is ruled out or is open, the
//!   statements and rules it follows from, none of which can be dropped, and which of them
//!   it cannot do without (drop that one alone and it no longer follows).
//!
//! Nothing is reported on the search's word, as in the module `constraints`:
//! - a scenario counts only once every statement and rule accepts it *as written*, read
//!   from the theory by code that knows nothing of the clauses they compile to;
//! - "cannot hold together" and "follows" count as proved only by unit propagation run on
//!   the checking side, or with a refutation that a checker replays: plain unit
//!   propagation again ([`cdcl_open::rup_refutes`]), or the Harnais's own checker when the
//!   feature `harness` is on and the clauses fit its bounds;
//! - "cheapest" and "no other repair" count as proved only when every conflict they rest on
//!   is proved so, and a second routine, which shares nothing with the one that found the
//!   repairs, counts the same.
//!
//! What is proved is proved *of what was stated*: a rule that is wrong gives conclusions
//! that are proved and wrong. [`Origin`] keeps apart what a host states and what a call
//! adds, and the tool bound to a host never lets a call add to what is certain
//! (`ResolveTool::over`, feature `harness`).
//!
//! When the work allowed to one call runs out first, the answer says what is still open.
//! This module needs neither a clock nor the harness: a host that holds its own graph calls
//! [`Theory`] directly. `ResolveTool` is the harness tool `resolve_claims`.
use crate::cdcl_open::{self, Budget};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

mod answer;
mod audit;
mod engine;
mod focus;
pub mod graph;
mod proof;
mod read;
mod rotation;
#[cfg(feature = "harness")]
mod tool;

pub use audit::{Audit, audit_parameters, audit_shown};
#[cfg(feature = "harness")]
pub use tool::{AUDIT_TOOL, AuditTool, ResolveTool, TOOL, run, spec};

/// Claims and choices referenced by a call, for hosts that read by name.
/// In a choice declaration the name is a key or a `name` field. Elsewhere,
/// field names, rule labels and possible values do not name host claims.
/// This is a lookup hint. [`Theory::extend`] still validates the request.
pub fn mentioned(request: &Value) -> BTreeSet<String> {
    let mut names = BTreeSet::new();
    let mut add = |name: &str| {
        if let Ok(name) = name_of(name) {
            names.insert(name);
        }
    };
    match request.get("choices") {
        Some(Value::Object(map)) => {
            for name in map.keys() {
                add(name);
            }
        }
        Some(Value::Array(entries)) => {
            for entry in entries {
                if let Some(name) = entry.get("name").and_then(Value::as_str) {
                    add(name);
                }
            }
        }
        _ => {}
    }
    // Outside declarations and rule labels, each string in a valid call
    // is a literal. Follow the same splitting rules as Theory::lit.
    let mut left = vec![request];
    while let Some(value) = left.pop() {
        match value {
            Value::String(text) => {
                let body = text.trim_start().strip_prefix('!').unwrap_or(text);
                add(body.split_once('=').map_or(body, |(name, _)| name));
            }
            Value::Array(values) => left.extend(values),
            Value::Object(fields) => {
                for (key, value) in fields {
                    if !matches!(key.as_str(), "choices" | "name") {
                        left.push(value);
                    }
                }
            }
            _ => {}
        }
    }
    names
}

/// The claims and choices a call asks about: those of its `why`. A claim the host holds as
/// known links nothing ([`graph`]): a call that only cites one, in a rule of its own or in
/// what it states, is read with the statement that holds it as known and no more. A call
/// that asks why of it is read with everything that names it.
pub fn asked(request: &Value) -> BTreeSet<String> {
    let why = request.get("why").and_then(Value::as_array);
    let literals = why.into_iter().flatten().filter_map(Value::as_str);
    literals
        .filter_map(|text| {
            let body = text.trim_start().strip_prefix('!').unwrap_or(text);
            name_of(body.split_once('=').map_or(body, |(name, _)| name)).ok()
        })
        .collect()
}

const MAX_NAME: usize = 64;
/// A rule's name is a label, not the rule: two claim names and a verb do not always fit.
const MAX_RULE_NAME: usize = 80;
const MAX_VALUES: usize = 256;
const MAX_REPAIRS: usize = 20;
const MAX_WHY: usize = 32;
/// The most a statement or a rule can be trusted and still be given up.
pub const MAX_TRUST: u32 = 1_000;

// A one-value domain alone proves a fact the host did not supply.
fn min_choice_values(guarded: bool) -> usize {
    if guarded { 2 } else { 1 }
}

/// How large a theory may grow: claims, choices, statements and rules, literals listed,
/// and literals of the clauses once written, estimated before any is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Sizes {
    claims: usize,
    choices: usize,
    items: usize,
    literals: usize,
    encoded: usize,
}

/// What one request may add ([`Theory::extend`]): a model writes it.
const REQUEST: Sizes = Sizes {
    claims: 4_096,
    choices: 512,
    items: 8_192,
    literals: 65_536,
    encoded: 2_000_000,
};
/// What a host may state in all: its own graph, bounded so that memory is.
const HOST: Sizes = Sizes {
    claims: 1 << 20,
    choices: 1 << 16,
    items: 1 << 21,
    literals: 1 << 23,
    encoded: 8_000_000,
};

/// What one call may spend. Work is counted, not timed: the same theory under the same
/// limits gives the same answer on any machine.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    /// Every search of the call, the ones that write a proof included.
    pub search: Budget,
    /// Unit-propagation checks of the proof replays, and steps of the counting routines.
    pub checks: u64,
}

impl Limits {
    /// A call an agent waits for. A graph of a thousand claims is answered in a few
    /// milliseconds; only a hard combinatorial question comes near the limit, which is on
    /// the order of a second of work.
    pub const DEFAULT: Limits = Limits {
        search: Budget {
            conflicts: 50_000,
            decisions: 1_000_000,
            propagations: 10_000_000,
            steps: 150_000_000,
        },
        checks: 150_000_000,
    };
    /// A call made often and for little, such as a character's turn in a game: a hundredth
    /// of the work of [`Limits::DEFAULT`]. A theory of a few hundred claims is still
    /// answered whole; a hard one gets an honest "open" within a few milliseconds.
    pub const QUICK: Limits = Limits {
        search: Budget {
            conflicts: 500,
            decisions: 10_000,
            propagations: 100_000,
            steps: 1_500_000,
        },
        checks: 1_500_000,
    };
}

impl Default for Limits {
    fn default() -> Self {
        Self::DEFAULT
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
enum Atom {
    Claim(u32),
    /// A choice and the index of one of its values.
    Pick(u32, u32),
}

// A literal must stay Copy and survive cloning, extension and independent
// reconstruction. Cache a fingerprint once per declaration. Lengths delimit
// normalized UTF-8 fields, including every value in domain order.
type Declaration = [u8; 32];

fn declaration(name: &str, values: &[String]) -> Declaration {
    use sha2::{Digest, Sha256};
    let mut digest = Sha256::new();
    for field in std::iter::once(name).chain(values.iter().map(String::as_str)) {
        digest.update((field.len() as u64).to_le_bytes());
        digest.update(field.as_bytes());
    }
    digest.finalize().into()
}

/// A claim, or a value of a choice, held true or false. `!lit` is its opposite.
/// A handle matches a declaration by slot and SHA-256 fingerprint of the
/// name and ordered domain. It carries no authority over the theory.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Lit {
    atom: Atom,
    holds: bool,
    declaration: Declaration,
}

impl std::ops::Not for Lit {
    type Output = Lit;
    fn not(self) -> Lit {
        Lit {
            holds: !self.holds,
            ..self
        }
    }
}

/// Who stated something. A host's statements are the ground a call reasons on; what a call
/// adds is never more than the call's own word.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Origin {
    Host,
    Call,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Body {
    If {
        when: Vec<Lit>,
        then: Vec<Lit>,
        any: bool,
    },
    /// Not all of these together.
    Never(Vec<Lit>),
    /// At least one of these.
    Any(Vec<Lit>),
    /// Between `min` and `max` of these hold, each listed position counted.
    Count {
        min: usize,
        max: usize,
        of: Vec<Lit>,
    },
}

/// A rule under construction: [`Rule::when`], [`Rule::never`], [`Rule::any`],
/// [`Rule::at_most`], [`Rule::at_least`], [`Rule::exactly`], [`Rule::between`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Rule {
    name: Option<String>,
    body: Body,
    trust: Option<u32>,
}

/// The first half of an `if`: [`When::then`] or [`When::then_any`] ends it.
#[derive(Clone, Debug)]
pub struct When(Vec<Lit>);

impl When {
    /// When all the conditions hold, all of these hold.
    pub fn then(self, all: impl IntoIterator<Item = Lit>) -> Rule {
        Rule::of(Body::If {
            when: self.0,
            then: all.into_iter().collect(),
            any: false,
        })
    }
    /// When all the conditions hold, at least one of these holds.
    pub fn then_any(self, one: impl IntoIterator<Item = Lit>) -> Rule {
        Rule::of(Body::If {
            when: self.0,
            then: one.into_iter().collect(),
            any: true,
        })
    }
}

impl Rule {
    fn of(body: Body) -> Rule {
        Rule {
            name: None,
            body,
            trust: None,
        }
    }
    /// The conditions of an `if`. A justification with several premises lists them all.
    pub fn when(conditions: impl IntoIterator<Item = Lit>) -> When {
        When(conditions.into_iter().collect())
    }
    /// These never all hold together. With two literals: one excludes the other.
    pub fn never(together: impl IntoIterator<Item = Lit>) -> Rule {
        Rule::of(Body::Never(together.into_iter().collect()))
    }
    /// At least one of these holds.
    pub fn any(of: impl IntoIterator<Item = Lit>) -> Rule {
        Rule::of(Body::Any(of.into_iter().collect()))
    }
    pub fn at_most(max: usize, of: impl IntoIterator<Item = Lit>) -> Rule {
        Rule::between(0, max, of)
    }
    pub fn at_least(min: usize, of: impl IntoIterator<Item = Lit>) -> Rule {
        Rule::between(min, usize::MAX, of)
    }
    pub fn exactly(count: usize, of: impl IntoIterator<Item = Lit>) -> Rule {
        Rule::between(count, count, of)
    }
    /// Between `min` and `max` of these hold, both ends included.
    pub fn between(min: usize, max: usize, of: impl IntoIterator<Item = Lit>) -> Rule {
        Rule::of(Body::Count {
            min,
            max,
            of: of.into_iter().collect(),
        })
    }
    /// A label of at most 80 characters, shown in the answer in place of what the rule
    /// says. A rule left unnamed is shown as written (`if a then b`), which is often the
    /// better reading for a rule read out of a graph.
    pub fn named(mut self, name: impl Into<String>) -> Rule {
        self.name = Some(name.into());
        self
    }
    /// The rule can be given up at this cost (`1..=MAX_TRUST`). The default is firm,
    /// except in a guarded call where it is [`MAX_TRUST`].
    pub fn trusted(mut self, trust: u32) -> Rule {
        self.trust = Some(trust);
        self
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Said {
    Known,
    Assumed,
    /// Taken as true for one call, whatever else is known: "what if".
    Supposed,
    /// Stated as known by a call bound to a host: held, with the highest trust, and no more.
    Stated,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum What {
    Statement {
        said: Said,
        lit: Lit,
    },
    /// The rule and its rank among the rules of its origin, from 1.
    Rule {
        number: usize,
        name: Option<String>,
        body: Body,
    },
    /// A choice takes exactly one of its values.
    Domain(u32),
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Item {
    what: What,
    /// What giving it up costs; `None` for what is never given up.
    trust: Option<u32>,
    origin: Origin,
}

/// One statement or rule of a theory, as the answer refers to it.
///
/// This index is positional. Use it with the originating theory or a clone that
/// retains the same entries. An unrelated theory may have a different item at
/// this position or no such position. Accessors panic for an out-of-range index.
/// Before interpreting IDs from an answer, check [`Answer::matches_theory`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ItemId(usize);

impl ItemId {
    /// Its rank among the statements and rules of its theory, in the order they were
    /// stated: the `id` of the structured answer.
    pub fn index(self) -> usize {
        self.0
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Choice {
    declaration: Declaration,
    name: String,
    values: Vec<String>,
}

/// Claims, choices, statements and rules. Build one with the methods below, or read one
/// from a request with [`Theory::parse`]; [`Theory::resolve`] answers it.
#[derive(Clone, Debug)]
pub struct Theory {
    claims: Arc<Vec<String>>,
    claim_declarations: Arc<Vec<Declaration>>,
    claim_at: BTreeMap<String, u32>,
    choices: Arc<Vec<Choice>>,
    choice_at: BTreeMap<String, u32>,
    items: Arc<Vec<Item>>,
    /// Rules stated so far, per origin: a rule is called by its rank.
    rules: [usize; 2],
    /// Values and literals listed so far.
    counted: usize,
    /// Literals the clauses will hold, estimated.
    encoded: usize,
    /// How large the theory may grow, and its size when the request being read began:
    /// a request is bounded by what it adds.
    cap: Sizes,
    floor: Sizes,
    /// Who states what is added from now on.
    speaker: Option<Speaker>,
    /// This theory is a part of a host's, and the host holds, outside it, something that
    /// can be given up: an answer words its repairs as on the whole host.
    gives_elsewhere: bool,
    /// Claims this theory holds for certain and that more than this theory names
    /// ([`Theory::named_elsewhere`]).
    elsewhere: BTreeSet<u32>,
}

impl Default for Theory {
    fn default() -> Self {
        let none = Sizes {
            claims: 0,
            choices: 0,
            items: 0,
            literals: 0,
            encoded: 0,
        };
        Theory {
            claims: Arc::default(),
            claim_declarations: Arc::default(),
            claim_at: BTreeMap::new(),
            choices: Arc::default(),
            choice_at: BTreeMap::new(),
            items: Arc::default(),
            rules: [0; 2],
            counted: 0,
            encoded: 0,
            cap: HOST,
            floor: none,
            speaker: None,
            gives_elsewhere: false,
            elsewhere: BTreeSet::new(),
        }
    }
}

/// A call speaking over a host's theory, and whether its "known" is taken at its word.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Speaker {
    demote: bool,
}

fn name_of(raw: &str) -> Result<String, String> {
    let name = raw.trim();
    if name.is_empty() {
        return Err("a name cannot be empty".into());
    }
    if name.chars().count() > MAX_NAME {
        return Err(format!("a name has at most {MAX_NAME} characters"));
    }
    if name.contains(['=', '!']) || name.chars().any(char::is_control) {
        return Err("a name cannot contain '=', '!' or control characters".into());
    }
    Ok(name.to_string())
}

fn trust_of(trust: u32) -> Result<u32, String> {
    if (1..=MAX_TRUST).contains(&trust) {
        Ok(trust)
    } else {
        Err(format!("a trust is a whole number from 1 to {MAX_TRUST}"))
    }
}

/// Literals of the clauses that say at most `k` of `n` literals hold, from above.
fn at_most_weight(n: usize, k: usize) -> usize {
    if k >= n {
        0
    } else if k == 0 {
        n
    } else if k == 1 && n <= engine::PAIRWISE {
        n * (n - 1)
    } else {
        n.saturating_mul(k).saturating_mul(7)
    }
}

impl Theory {
    pub fn new() -> Self {
        Self::default()
    }

    /// From now on, statements and rules are a call's and no longer the host's, and the
    /// answer tells the two apart. The call is taken at its word: what it states as known
    /// is known.
    pub fn begin_call(&mut self) {
        self.speaker = Some(Speaker { demote: false });
    }

    /// As [`Theory::begin_call`], for a call whose word is never more than an assumption:
    /// what it states as known is held with the highest trust, its rules can be given up
    /// at the same price, and only what it supposes ([`Theory::suppose`]) is taken as
    /// said. What is certain then rests on the host's statements and on the supposition
    /// alone, and a conflict is repaired at the call's expense before the host's.
    pub fn begin_guarded_call(&mut self) {
        self.speaker = Some(Speaker { demote: true });
    }

    /// Reconstruct a handle only for an atom already declared here.
    fn literal(&self, atom: Atom, holds: bool) -> Lit {
        let declaration = match atom {
            Atom::Claim(i) => self.claim_declarations[i as usize],
            Atom::Pick(c, _) => self.choices[c as usize].declaration,
        };
        Lit {
            atom,
            holds,
            declaration,
        }
    }

    /// Whether `lit` names the same declaration at the same slot.
    pub fn has(&self, lit: Lit) -> bool {
        match lit.atom {
            Atom::Claim(i) => self.claim_declarations.get(i as usize) == Some(&lit.declaration),
            Atom::Pick(c, j) => self.choices.get(c as usize).is_some_and(|choice| {
                (j as usize) < choice.values.len() && choice.declaration == lit.declaration
            }),
        }
    }

    fn admit(&self, lits: &[Lit]) -> Result<(), String> {
        if lits.iter().all(|&l| self.has(l)) {
            Ok(())
        } else {
            Err("a literal of another theory".into())
        }
    }

    fn origin(&self) -> Origin {
        match self.speaker {
            Some(_) => Origin::Call,
            None => Origin::Host,
        }
    }

    fn demoted(&self) -> bool {
        self.speaker.is_some_and(|s| s.demote)
    }

    /// The claim of this name, declared on first use, as the literal that says it holds.
    pub fn claim(&mut self, name: &str) -> Result<Lit, String> {
        let name = name_of(name)?;
        if self.choice_at.contains_key(&name) {
            return Err(format!(
                "\"{name}\" is a choice: write \"{name}=<one of its values>\""
            ));
        }
        let i = match self.claim_at.get(&name) {
            Some(&i) => i,
            None => {
                if self.claims.len() >= self.cap.claims {
                    let most = self.cap.claims - self.floor.claims;
                    return Err(format!("at most {most} claims"));
                }
                let i = self.claims.len() as u32;
                self.claim_at.insert(name.clone(), i);
                Arc::make_mut(&mut self.claim_declarations).push(declaration(&name, &[]));
                Arc::make_mut(&mut self.claims).push(name);
                i
            }
        };
        Ok(self.literal(Atom::Claim(i), true))
    }

    /// Declare a choice that takes exactly one of `values`. On error the
    /// theory retains neither the declaration nor a charge against its limits.
    pub fn choice<S: AsRef<str>>(&mut self, name: &str, values: &[S]) -> Result<(), String> {
        let name = name_of(name)?;
        if self.choice_at.contains_key(&name) {
            return Err(format!("the choice \"{name}\" is declared twice"));
        }
        if self.claim_at.contains_key(&name) {
            return Err(format!("\"{name}\" is already a claim"));
        }
        if self.choices.len() >= self.cap.choices {
            let most = self.cap.choices - self.floor.choices;
            return Err(format!("at most {most} choices"));
        }
        let min = min_choice_values(self.demoted());
        if !(min..=MAX_VALUES).contains(&values.len()) {
            return Err(format!(
                "choice \"{name}\": its values are a list of {min} to {MAX_VALUES} names"
            ));
        }
        let mut list: Vec<String> = Vec::with_capacity(values.len());
        for v in values {
            let v = name_of(v.as_ref())
                .map_err(|e| format!("choice \"{name}\", value \"{}\": {e}", v.as_ref()))?;
            if list.contains(&v) {
                return Err(format!(
                    "choice \"{name}\": the value \"{v}\" is listed twice"
                ));
            }
            list.push(v);
        }
        let m = list.len();
        let weight = m + at_most_weight(m, 1);
        // Check the whole domain before publishing its index or copying shared data.
        self.reserve_item(m, weight, |_| {
            format!("the choice {name} (exactly one value)")
        })?;
        let c = self.choices.len() as u32;
        self.choice_at.insert(name.clone(), c);
        Arc::make_mut(&mut self.choices).push(Choice {
            declaration: declaration(&name, &list),
            name,
            values: list,
        });
        self.push_reserved(What::Domain(c), None);
        Ok(())
    }

    /// The literal that says `choice` takes `value`.
    pub fn pick(&self, choice: &str, value: &str) -> Result<Lit, String> {
        let (choice, value) = (choice.trim(), value.trim());
        let Some(&c) = self.choice_at.get(choice) else {
            return Err(format!(
                "\"{choice}\" is not a declared choice ({})",
                self.declared()
            ));
        };
        let values = &self.choices[c as usize].values;
        let Some(j) = values.iter().position(|v| v == value) else {
            return Err(format!(
                "\"{value}\" is not a value of \"{choice}\" (its values: {})",
                values.join(", ")
            ));
        };
        Ok(self.literal(Atom::Pick(c, j as u32), true))
    }

    fn declared(&self) -> String {
        if self.choices.is_empty() {
            "no choice is declared: declare it in \"choices\"".into()
        } else {
            let names: Vec<&str> = self.choices.iter().map(|c| c.name.as_str()).collect();
            format!("declared choices: {}", names.join(", "))
        }
    }

    /// A literal as a request writes it: `"claim"`, `"!claim"`, `"choice=value"` or
    /// `"!choice=value"`. A claim is declared on first use.
    pub fn lit(&mut self, text: &str) -> Result<Lit, String> {
        let (holds, body) = match text.trim_start().strip_prefix('!') {
            Some(rest) => (false, rest),
            None => (true, text),
        };
        let lit = match body.split_once('=') {
            Some((choice, value)) => self.pick(choice, value)?,
            None => self.claim(body)?,
        };
        Ok(if holds { lit } else { !lit })
    }

    /// The literal as a request writes it, or the empty string (never a
    /// valid name) if the literal does not belong to this theory.
    pub fn name(&self, lit: Lit) -> String {
        if !self.has(lit) {
            return String::new();
        }
        let body = match lit.atom {
            Atom::Claim(i) => self.claims[i as usize].clone(),
            Atom::Pick(c, j) => {
                let choice = &self.choices[c as usize];
                format!("{}={}", choice.name, choice.values[j as usize])
            }
        };
        if lit.holds { body } else { format!("!{body}") }
    }

    // Commit both counters together, and only after all limits pass.
    fn reserve_item(
        &mut self,
        size: usize,
        weight: usize,
        describe: impl FnOnce(&Self) -> String,
    ) -> Result<(), String> {
        let counted = self.counted.saturating_add(size);
        if counted > self.cap.literals {
            let most = self.cap.literals - self.floor.literals;
            return Err(format!("at most {most} values and literals in all"));
        }
        if self.items.len() >= self.cap.items {
            let most = self.cap.items - self.floor.items;
            return Err(format!("at most {most} statements and rules in all"));
        }
        let encoded = self.encoded.saturating_add(weight);
        if encoded > self.cap.encoded {
            return Err(format!(
                "the theory is too large once written out; {} is what went past the limit: \
                 list fewer literals in it, or split it",
                describe(self)
            ));
        }
        self.counted = counted;
        self.encoded = encoded;
        Ok(())
    }

    fn push_reserved(&mut self, what: What, trust: Option<u32>) -> ItemId {
        let origin = self.origin();
        Arc::make_mut(&mut self.items).push(Item {
            what,
            trust,
            origin,
        });
        ItemId(self.items.len() - 1)
    }

    fn push(
        &mut self,
        what: What,
        trust: Option<u32>,
        size: usize,
        weight: usize,
    ) -> Result<ItemId, String> {
        self.reserve_item(size, weight, |t| {
            answer::item_words(t, &what, trust, t.origin())
        })?;
        Ok(self.push_reserved(what, trust))
    }

    fn state(&mut self, said: Said, lit: Lit, trust: Option<u32>) -> Result<ItemId, String> {
        self.admit(&[lit])?;
        self.push(What::Statement { said, lit }, trust, 1, 1)
    }

    /// `lit` is known: it is never given up. From a call that is not taken at its word
    /// ([`Theory::begin_guarded_call`]), it is held with the highest trust instead.
    pub fn known(&mut self, lit: Lit) -> Result<ItemId, String> {
        if self.demoted() {
            self.state(Said::Stated, lit, Some(MAX_TRUST))
        } else {
            self.state(Said::Known, lit, None)
        }
    }

    /// `lit` is assumed: held until it conflicts, and given up at the cost `trust`
    /// (`1..=MAX_TRUST`).
    pub fn assume(&mut self, lit: Lit, trust: u32) -> Result<ItemId, String> {
        let trust = trust_of(trust)?;
        self.state(Said::Assumed, lit, Some(trust))
    }

    /// `lit` is taken as true for this theory, as a question: "what if". It is never given
    /// up, and the answer names it as a supposition wherever it weighs.
    pub fn suppose(&mut self, lit: Lit) -> Result<ItemId, String> {
        self.state(Said::Supposed, lit, None)
    }

    /// Add a rule. From a call that is not taken at its word, a firm rule is held with the
    /// highest trust instead.
    pub fn rule(&mut self, rule: Rule) -> Result<ItemId, String> {
        let Rule { name, body, trust } = rule;
        let name = match name {
            None => None,
            Some(n) => {
                let n = n.trim().to_string();
                if n.is_empty() || n.chars().count() > MAX_RULE_NAME {
                    return Err(format!("a rule's name has 1 to {MAX_RULE_NAME} characters"));
                }
                if n.chars().any(char::is_control) {
                    return Err("a rule's name cannot contain control characters".into());
                }
                Some(n)
            }
        };
        let trust = match trust {
            Some(t) => Some(trust_of(t)?),
            None if self.demoted() => Some(MAX_TRUST),
            None => None,
        };
        match &body {
            Body::If { when, then, .. } => {
                self.admit(when)?;
                self.admit(then)?;
            }
            Body::Never(of) | Body::Any(of) | Body::Count { of, .. } => self.admit(of)?,
        }
        let (size, weight) = match &body {
            Body::If { when, then, any } => {
                if then.is_empty() {
                    return Err("an \"if\" needs something that then holds".into());
                }
                let weight = if *any {
                    when.len() + then.len()
                } else {
                    then.len().saturating_mul(when.len() + 1)
                };
                (when.len() + then.len(), weight)
            }
            Body::Never(of) | Body::Any(of) => {
                if of.is_empty() {
                    return Err("a rule needs at least one literal".into());
                }
                (of.len(), of.len())
            }
            Body::Count { min, max, of } => {
                if min > max {
                    return Err("a count needs its least no greater than its most".into());
                }
                let n = of.len();
                let least = match *min {
                    0 => 0,
                    1 => n,
                    m if m > n => 1,
                    m => at_most_weight(n, n - m),
                };
                (n, least.saturating_add(at_most_weight(n, *max)))
            }
        };
        let at = self.origin() as usize;
        let number = self.rules[at] + 1;
        let id = self.push(
            What::Rule { number, name, body },
            trust,
            size,
            weight.max(1),
        )?;
        self.rules[at] = number;
        Ok(id)
    }

    /// An edge of a graph of claims: `from` cannot hold without `to`.
    pub fn implies(&mut self, from: Lit, to: Lit) -> Result<ItemId, String> {
        self.rule(Rule::when([from]).then([to]))
    }

    /// An edge of a graph of claims: `a` and `b` never hold together.
    pub fn excludes(&mut self, a: Lit, b: Lit) -> Result<ItemId, String> {
        self.rule(Rule::never([a, b]))
    }

    /// The statement or rule as the answer words it.
    pub fn describe(&self, item: ItemId) -> String {
        let it = &self.items[item.0];
        answer::item_words(self, &it.what, it.trust, it.origin)
    }

    /// How many statements and rules the theory holds: the number an answer's `id` stays
    /// below.
    pub fn size(&self) -> usize {
        self.items.len()
    }

    /// Who stated it.
    pub fn origin_of(&self, item: ItemId) -> Origin {
        self.items[item.0].origin
    }

    /// What giving it up costs; `None` for what is never given up.
    pub fn trust_of(&self, item: ItemId) -> Option<u32> {
        self.items[item.0].trust
    }

    /// Read a request ([`Theory::extend`]) into a new theory.
    pub fn parse(request: &Value) -> Result<(Theory, Query), String> {
        let mut theory = Theory::new();
        let query = theory.extend(request)?;
        Ok((theory, query))
    }

    /// This theory is a part of a larger one, cut at a claim it holds for certain: one it
    /// states as known, or one that its firm rules give from what it states as known. The
    /// larger one says more of that claim than is here. A host that hands over such a part
    /// says so for each claim it cut at ([`graph::theory_around`] does), since such a claim
    /// is the same whatever else is said of it, but what else gives it is not read. An
    /// answer then does not say that a consequence cannot do without the statement that
    /// holds the claim as known, or without a statement or a rule the claim follows from:
    /// it says that this was not looked into.
    pub fn named_elsewhere(&mut self, claim: Lit) -> Result<(), String> {
        match claim.atom {
            Atom::Claim(at) if self.has(claim) => {
                self.elsewhere.insert(at);
                Ok(())
            }
            _ => Err("not a claim of this theory".into()),
        }
    }

    /// Where this theory does not hold together: its parts, which share no claim and no
    /// choice but the claims that are certain, each read on its own. A claim is certain
    /// when the theory states it as known, or when its firm rules give it from what it
    /// states as known. A part that does not hold is shown with the answer a call naming
    /// it alone would get, its conflict and what mending it gives up, for the first
    /// `show` of them; the others are counted, and a literal of each is given, which a
    /// call may ask why of to read that part. The whole theory holds together exactly
    /// when every part does; a part the limits do not settle is said so, and the theory
    /// is then not said to hold.
    ///
    /// This reads all of the theory: its cost is that of the host, not of a question.
    pub fn audit(&self, limits: Limits, show: usize) -> Audit {
        Audit::of(self, limits, show, focus::Certainty::Given)
    }

    /// [`Theory::audit`] with the theory cut as a store read by its edges is
    /// ([`graph::theory_around`]): at the claims it states as known, and at those that do
    /// not hold because of them. What this names is then where a call over that store finds
    /// it. The one difference is a claim that what is known needs: it is certain, and here
    /// it links what rests on it all the same.
    pub fn audit_as_read_by_edges(&self, limits: Limits, show: usize) -> Audit {
        Audit::of(self, limits, show, focus::Certainty::Falls)
    }

    /// Whether this statement is on a claim that more than this theory names.
    fn states_elsewhere(&self, item: ItemId) -> bool {
        match &self.items[item.0].what {
            What::Statement { lit, .. } => match lit.atom {
                Atom::Claim(at) => self.elsewhere.contains(&at),
                Atom::Pick(..) => false,
            },
            _ => false,
        }
    }

    /// How many claims this theory holds for certain that more than this theory names
    /// ([`Theory::named_elsewhere`]): what an answer on it does not speak for.
    pub fn known_named_elsewhere(&self) -> usize {
        self.elsewhere.len()
    }

    /// Internal closed theory for a composition. No partial graph reads.
    #[cfg(feature = "composition")]
    pub(crate) fn resolve_metered(&self, query: &Query, limits: Limits) -> (Answer, u64, u64, u64) {
        debug_assert!(self.elsewhere.is_empty());
        engine::Engine::new(self, limits).metered(query)
    }

    /// Answer the query within the limits.
    pub fn resolve(&self, query: &Query, limits: Limits) -> Answer {
        let mut answer = engine::Engine::new(self, limits).answer(query);
        if !self.elsewhere.is_empty() {
            // Whatever is said of such a claim alone: what holds it as known, and with it
            // an assumption or a supposition of the same, which that statement makes
            // needless here but may not be so where the rest was not read.
            let mut facts: Vec<usize> = vec![];
            let mut stated: BTreeSet<u32> = BTreeSet::new();
            for (at, item) in self.items.iter().enumerate() {
                if !self.states_elsewhere(ItemId(at)) {
                    continue;
                }
                facts.push(at);
                if let (None, Origin::Host, What::Statement { lit, .. }) =
                    (item.trust, item.origin, &item.what)
                {
                    stated.extend(match lit.atom {
                        Atom::Claim(claim) => Some(claim),
                        Atom::Pick(..) => None,
                    });
                }
            }
            // And whatever the claim follows from, when no statement holds it as known:
            // it is one that firm rules give.
            if stated.len() < self.elsewhere.len() {
                let given = focus::giving(self, &self.elsewhere);
                facts.extend(given.into_iter().map(|at| at as usize));
                facts.sort_unstable();
                facts.dedup();
            }
            let facts: Vec<ItemId> = facts.into_iter().map(ItemId).collect();
            answer.read_with(&facts);
        }
        answer
    }
}

/// What to work out beyond whether the theory holds together.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Query {
    /// Literals to explain: follows, ruled out or open, and from what.
    pub why: Vec<Lit>,
    /// How many repairs to list when the assumptions conflict (at least 1). See [`Answer::repairs`].
    pub repairs: usize,
    /// List what is certain and what is expected. One search per claim at most: turn it
    /// off when only [`Query::why`] matters.
    pub consequences: bool,
}

impl Default for Query {
    fn default() -> Self {
        Query {
            why: vec![],
            repairs: 1,
            consequences: true,
        }
    }
}

/// How a refutation was checked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Checker {
    /// By the Harnais's own checker, with the kind of certificate it accepted.
    Harnais(Certificate),
    /// By replaying an addition-only RUP proof with plain unit propagation.
    Replay,
    /// By unit propagation alone, run by the checking side on the clauses of what was
    /// stated: no search took part.
    Propagation,
    /// A rule that can never hold as written.
    Evident,
}

/// The kinds of refutation the Harnais's checker accepts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Certificate {
    Hall,
    Parity,
    Rup,
}

/// Whether the theory holds together.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    /// One scenario satisfies every statement and every rule, as written.
    Consistent,
    /// What is known holds together; the assumptions cannot all be kept with it.
    Conflict,
    /// What is known and the firm rules cannot hold together.
    Contradiction,
    /// The limits were reached first. [`Answer::known_holds`] tells how far the call got.
    Open,
}

/// Statements and rules that cannot hold together.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Conflict {
    pub items: Vec<ItemId>,
    /// None of them can be dropped: each smaller set holds together.
    pub smallest: bool,
    /// How the refutation was checked; `None` when the search refuted them but the
    /// refutation could not be checked within the limits: not to be taken as proved.
    pub proof: Option<Checker>,
}

/// What to give up so that the rest holds together. The rest was checked, as written.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Repair {
    pub give_up: Vec<ItemId>,
    /// The sum of the trusts given up. In a guarded call the host's share
    /// is minimized first, then the call's share. The sum is not the rank.
    pub cost: u64,
}

/// Where a consequence comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Level {
    /// From what is known (and supposed) and the firm rules alone.
    Certain,
    /// Once the assumptions hold as well.
    Expected,
    /// Once the first repair is made: what is left of the assumptions, with what is known.
    Repaired,
}

/// A literal that holds in every scenario of its level.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Consequence {
    pub lit: Lit,
    pub level: Level,
    /// `None`: the search found it forced, but the proof was not checked within the limits.
    pub proof: Option<Checker>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    Follows,
    RuledOut,
    /// Neither it nor its opposite follows: a checked scenario has it, another does not.
    Open,
    /// The limits were reached before the question was settled.
    Unsettled,
}

/// One statement or rule a consequence rests on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ground {
    pub item: ItemId,
    /// With this one alone dropped, does it still follow? `Some(true)`: it does not, the
    /// consequence cannot do without it. `Some(false)`: something else gives it as well.
    /// `None`: not settled within the limits.
    pub needed: Option<bool>,
}

/// The answer to one literal of [`Query::why`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reason {
    pub lit: Lit,
    pub verdict: Verdict,
    /// For what follows or is ruled out.
    pub level: Option<Level>,
    /// What it rests on.
    pub from: Vec<Ground>,
    /// None of `from` can be dropped.
    pub smallest: bool,
    pub proof: Option<Checker>,
    /// No statement and no rule mentions it: nothing can be said of it.
    pub unmentioned: bool,
}

// Retain the exact source of every positional reference. Cloning the
// three Arcs is cheap even for a host with a large graph. Only a later
// mutation must copy a shared vector. Equality also accepts an independent,
// structurally identical reconstruction, including the rule bodies.
#[derive(Clone, PartialEq, Eq)]
struct AnswerSource {
    claims: Arc<Vec<String>>,
    choices: Arc<Vec<Choice>>,
    items: Arc<Vec<Item>>,
    speaker: Option<Speaker>,
}

// Avoid exposing the whole host graph through the answer's derived Debug.
impl std::fmt::Debug for AnswerSource {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("AnswerSource(..)")
    }
}

impl Theory {
    fn answer_source(&self) -> AnswerSource {
        AnswerSource {
            claims: Arc::clone(&self.claims),
            choices: Arc::clone(&self.choices),
            items: Arc::clone(&self.items),
            speaker: self.speaker,
        }
    }
}

/// What one call found. [`Answer::text`] is what a model reads, [`Answer::json`] what a
/// host stores.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Answer {
    source: AnswerSource,
    status: Status,
    known_holds: bool,
    conflict: Option<Conflict>,
    repairs: Vec<Repair>,
    cheapest_proved: bool,
    /// `Some(true)`: proved that no other repair exists that holds none of the listed ones.
    no_other_repair: Option<bool>,
    /// The limits stopped the search for repairs.
    repairs_open: bool,
    consequences: Vec<Consequence>,
    /// Literals the limits left unexamined.
    unexamined: usize,
    derived: bool,
    why: Vec<Reason>,
    conflicts: u64,
    /// Statements that hold a claim as known and that more of the host names than was
    /// read: of such a ground it is not said that the consequence cannot do without it.
    beyond: Vec<ItemId>,
}

impl Answer {
    /// Whether this theory still matches the snapshot used for this answer.
    /// Check once before passing IDs from this answer to [`Theory::describe`],
    /// [`Theory::origin_of`] or [`Theory::trust_of`]. An independently rebuilt
    /// theory with the same declarations, items and call mode also matches.
    /// [`Answer::text`] and [`Answer::json`] perform this check automatically.
    #[must_use]
    pub fn matches_theory(&self, t: &Theory) -> bool {
        self.source == t.answer_source()
    }

    pub fn status(&self) -> Status {
        self.status
    }
    /// What is known and the firm rules hold together (a checked scenario).
    pub fn known_holds(&self) -> bool {
        self.known_holds
    }
    /// The contradiction or the conflict found.
    pub fn conflict(&self) -> Option<&Conflict> {
        self.conflict.as_ref()
    }
    /// What to give up, in order of lost trust. Guarded calls minimize the host's
    /// loss first, then the call's. Each repair was checked to leave the rest consistent.
    pub fn repairs(&self) -> &[Repair] {
        &self.repairs
    }
    /// Whether the first repair is proved optimal in the order of [`Answer::repairs`].
    pub fn cheapest_proved(&self) -> bool {
        self.cheapest_proved
    }
    /// Proved: every other way to restore consistency gives up at least all of one of the
    /// listed repairs.
    pub fn no_other_repair(&self) -> bool {
        self.no_other_repair == Some(true)
    }
    /// What is certain and what is expected, proved or not ([`Consequence::proof`]).
    pub fn consequences(&self) -> &[Consequence] {
        &self.consequences
    }
    /// The level at which `lit` is proved to follow, when it is.
    pub fn follows(&self, lit: Lit) -> Option<Level> {
        self.consequences
            .iter()
            .find(|c| c.lit == lit && c.proof.is_some())
            .map(|c| c.level)
    }
    /// Literals the limits left unexamined when listing consequences.
    pub fn unexamined(&self) -> usize {
        self.unexamined
    }
    pub fn reasons(&self) -> &[Reason] {
        &self.why
    }
    /// Conflicts the searches of this call went through.
    pub fn conflicts(&self) -> u64 {
        self.conflicts
    }
}

/// The claims and the choices a statement or a rule names, a choice by its first value.
fn atoms(what: &What) -> impl Iterator<Item = Atom> + '_ {
    // One shape for the three, so that a host's worth of them asks for no memory.
    let (one, a, b): (Option<Atom>, &[Lit], &[Lit]) = match what {
        What::Statement { lit, .. } => (Some(lit.atom), &[], &[]),
        What::Domain(choice) => (Some(Atom::Pick(*choice, 0)), &[], &[]),
        What::Rule { body, .. } => match body {
            Body::If { when, then, .. } => (None, when, then),
            Body::Never(of) | Body::Any(of) | Body::Count { of, .. } => (None, of, &[]),
        },
    };
    one.into_iter().chain(a.iter().chain(b).map(|l| l.atom))
}

/// One value per claim, and one per value of each choice.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Scenario {
    claims: Vec<bool>,
    picks: Vec<Vec<bool>>,
}

impl Scenario {
    fn holds(&self, lit: Lit) -> bool {
        let on = match lit.atom {
            Atom::Claim(i) => self.claims[i as usize],
            Atom::Pick(c, j) => self.picks[c as usize][j as usize],
        };
        on == lit.holds
    }
}

#[cfg(test)]
mod tests;
