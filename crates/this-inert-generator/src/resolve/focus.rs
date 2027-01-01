//! What a bound call can reach. A host's statements and rules fall into parts that share no
//! claim and no choice but the claims the host holds as known: nothing in one part bears on
//! another. A call is answered on the parts its own names reach, as if they were the whole
//! host, and on nothing else. The work of a call then follows what the call is about, not
//! the size of the host.
//!
//! A claim the host holds as known is the same in every scenario, whatever else is given
//! up: two rules that name it are not linked by it. Each is read with the statement that
//! holds it as known, and what one of them allows does not depend on the other. A fact a
//! thousand claims rest on does not make one part of them.
//!
//! So is a claim that firm rules give from what is held as known: a claim an observation
//! rules out, and each claim that cannot hold without it. Such a claim links nothing
//! either, and what names it is read with the statements and rules it follows from.
//!
//! Of each such claim only the rule that gives it is kept, with the other claims of that
//! rule: what it follows from is walked back from there, for the claims a call reads and
//! no other. A host may have as many claims that are certain as it has claims, each
//! resting on all those before it.
use super::*;
use std::collections::BTreeSet;

/// What of a host is certain, and links nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Certainty {
    /// What it states as known, and nothing more.
    #[cfg(all(test, feature = "harness"))]
    Stated,
    /// And the claims that do not hold because of that, as far as firm rules say so that
    /// ask one thing each, as an edge does: what a store read by its edges tells without
    /// reading all that rests on a fact ([`graph`](super::graph)).
    Falls,
    /// And all that its firm rules give from that.
    Given,
}

/// Each claim an item speaks of, with the way it would give it: `Some(true)` that it holds,
/// `Some(false)` that it does not, `None` when it may be either, as in a count.
fn each_way(what: &What, mut each: impl FnMut(u32, Option<bool>)) {
    let mut all = |of: &[Lit], way: &dyn Fn(bool) -> Option<bool>| {
        for l in of {
            if let Atom::Claim(claim) = l.atom {
                each(claim, way(l.holds));
            }
        }
    };
    match what {
        What::Statement { lit, .. } => all(std::slice::from_ref(lit), &Some),
        What::Domain(_) => {}
        What::Rule { body, .. } => match body {
            Body::If { when, then, .. } => {
                all(when, &|holds| Some(!holds));
                all(then, &Some);
            }
            Body::Never(of) => all(of, &|holds| Some(!holds)),
            Body::Any(of) => all(of, &Some),
            Body::Count { of, .. } => all(of, &|_| None),
        },
    }
}

/// What a rule asks when it speaks of claims only and comes to "one of these": each clause
/// is handed to `each`, a list of claims with the way each is wanted, in rising order, no
/// claim twice. `false`, and nothing handed, for a count, for a rule that names a value
/// of a choice, and for what is not a rule. `scratch` is where each clause is laid: a
/// host's worth of rules is read without asking for memory.
fn each_clause(
    what: &What,
    scratch: &mut Vec<(u32, bool)>,
    mut each: impl FnMut(&[(u32, bool)]),
) -> bool {
    // The two lists a clause is made of, each with whether its literals are wanted as
    // written, and whether the second gives a clause for each of its literals.
    type Wanted<'a> = (&'a [Lit], bool);
    let none: Wanted = (&[], true);
    let (first, second, apart): (Wanted, Wanted, bool) = match what {
        // What states a claim as known is read where it is stated, not here.
        What::Statement { .. } | What::Domain(_) => return false,
        What::Rule { body, .. } => match body {
            Body::If { when, then, any } => ((when, false), (then, true), !any),
            Body::Never(of) => ((of, false), none, false),
            Body::Any(of) => ((of, true), none, false),
            Body::Count { .. } => return false,
        },
    };
    let of_claims = |list: &[Lit]| list.iter().all(|l| matches!(l.atom, Atom::Claim(_)));
    if !of_claims(first.0) || !of_claims(second.0) {
        return false;
    }
    fn wanted((list, as_written): Wanted<'_>) -> impl Iterator<Item = (u32, bool)> + '_ {
        list.iter().filter_map(move |l| match l.atom {
            Atom::Claim(claim) => Some((claim, l.holds == as_written)),
            Atom::Pick(..) => None,
        })
    }
    let mut hand = |clause: &mut Vec<(u32, bool)>| {
        clause.sort_unstable();
        clause.dedup();
        // A clause that wants a claim both ways asks nothing.
        if !clause.windows(2).any(|pair| pair[0].0 == pair[1].0) {
            each(clause);
        }
    };
    if apart {
        for one in wanted(second) {
            scratch.clear();
            scratch.extend(wanted(first));
            scratch.push(one);
            hand(scratch);
        }
    } else {
        scratch.clear();
        scratch.extend(wanted(first).chain(wanted(second)));
        hand(scratch);
    }
    true
}

/// What the host holds for certain: the claims it states as known, one way only, and
/// those that firm rules then give, step by step.
struct Certain {
    /// Per claim: 1 that it holds, 2 that it does not, 0 that it is not settled.
    value: Vec<u8>,
    /// Where each settled claim stands among the settled ones, in the order they were
    /// settled: what is kept of them is laid end to end in that order. `u32::MAX` for a
    /// claim that is not settled.
    slot: Vec<u32>,
    /// The settled claims, in that order: those that are stated, then the others.
    settled: Vec<u32>,
    /// How many of them are stated.
    stated: usize,
    /// What each settled claim comes from: the statements that hold it as known, or the
    /// rule that gives it.
    on: Lists,
    /// The other claims by which that rule gives it, settled before it; none for a claim
    /// that is stated.
    with: Lists,
    /// Per statement and rule: firm, of settled claims only, and so under what they are.
    /// It says nothing that is not certain already.
    fact: Vec<bool>,
    /// The claims and choices each statement and rule names, numbered as the parts number
    /// them, laid end to end: the host is walked once, and read from here after that.
    names: Lists,
}

impl Certain {
    /// The order is fixed, so that two readers agree on what a claim follows from: at each
    /// step the firm rules that name a claim settled at the step before are read in the
    /// host's order, under what was settled before that step; a rule left with one claim
    /// to settle settles it, the first to do so being the one that gives it.
    ///
    /// `whole` reads every statement and rule; without it, only the host's own, and not
    /// what a call added to them.
    fn of(host: &Theory, certainty: Certainty, whole: bool) -> Certain {
        let claims = host.claims.len();
        let firm = |item: &Item| item.trust.is_none() && (whole || item.origin == Origin::Host);
        // Whether rules are followed from what is stated, and whether to every claim or
        // only to those that do not hold.
        let given = match certainty {
            #[cfg(all(test, feature = "harness"))]
            Certainty::Stated => false,
            Certainty::Falls | Certainty::Given => true,
        };
        let falls_only = certainty == Certainty::Falls;
        // How the host states each claim as known: 1 that it holds, 2 that it does not.
        // Stated both ways, a claim is not the same in every scenario: there is none.
        let mut value = vec![0u8; claims];
        let mut stating: Vec<(u32, u32)> = vec![];
        let mut names = Lists {
            at: Vec::with_capacity(host.items.len() + 1),
            all: Vec::with_capacity(2 * host.items.len()),
        };
        // Per statement and rule, whether it is a firm rule.
        let mut rule: Vec<bool> = Vec::with_capacity(host.items.len());
        // How many firm rules name each claim, counted on the way: where the list of
        // each begins, once summed.
        let mut from = vec![0u32; if given { claims + 1 } else { 0 }];
        for (at, item) in host.items.iter().enumerate() {
            let begins = names.all.len();
            names.at.push(begins as u32);
            let named = atoms(&item.what).map(|atom| Parts::node(host, atom));
            names.all.extend(named);
            let followed = given && matches!(item.what, What::Rule { .. }) && firm(item);
            rule.push(followed);
            if followed {
                for &node in &names.all[begins..] {
                    if (node as usize) < claims {
                        from[node as usize + 1] += 1;
                    }
                }
            }
            if let (true, What::Statement { lit, .. }) = (firm(item), &item.what) {
                if let Atom::Claim(claim) = lit.atom {
                    value[claim as usize] |= if lit.holds { 1 } else { 2 };
                    stating.push((claim, at as u32));
                }
            }
        }
        names.at.push(names.all.len() as u32);
        let both: Vec<bool> = value.iter().map(|&held| held == 3).collect();
        for claim in 0..claims {
            if both[claim] {
                value[claim] = 0;
            }
        }
        stating.retain(|&(claim, _)| value[claim as usize] != 0);
        stating.sort_unstable();
        let mut slot = vec![u32::MAX; claims];
        let mut settled: Vec<u32> = vec![];
        let begun = || Lists {
            at: vec![],
            all: vec![],
        };
        let (mut on, mut with) = (begun(), begun());
        for &(claim, at) in &stating {
            if settled.last() != Some(&claim) {
                slot[claim as usize] = settled.len() as u32;
                settled.push(claim);
                on.at.push(on.all.len() as u32);
                with.at.push(0);
            }
            on.all.push(at);
        }
        let stated = settled.len();
        let mut naming: Vec<u32> = vec![];
        if given && stated > 0 {
            // The firm rules that name each claim, laid end to end. What each asks is
            // worked out when it is read: few name a claim that is certain.
            for claim in 0..claims {
                from[claim + 1] += from[claim];
            }
            let mut fill = from.clone();
            naming = vec![0u32; from[claims] as usize];
            for at in (0..rule.len()).filter(|&at| rule[at]) {
                for &node in names.part(at as u32) {
                    if (node as usize) < claims {
                        naming[fill[node as usize] as usize] = at as u32;
                        fill[node as usize] += 1;
                    }
                }
            }
            drop(fill);
            let mut scratch: Vec<(u32, bool)> = vec![];
            // The claims settled before this step, and those settled at the last one: the
            // place of a claim among the settled ones says when it was settled.
            let (mut before, mut last) = (settled.len() as u32, 0usize);
            while last < settled.len() {
                let mut rules: Vec<u32> = settled[last..]
                    .iter()
                    .flat_map(|&claim| {
                        let (from, to) = (from[claim as usize], from[claim as usize + 1]);
                        naming[from as usize..to as usize].iter().copied()
                    })
                    .collect();
                rules.sort_unstable();
                rules.dedup();
                last = settled.len();
                for rule in rules {
                    let what = &host.items[rule as usize].what;
                    // What the rule gives under what was settled before this step, and by
                    // which claims: these stand after the others until it is known that
                    // the rule holds with them.
                    let mut gives: Vec<(u32, bool, u32)> = vec![];
                    let (mut clauses, kept) = (0, with.all.len());
                    each_clause(what, &mut scratch, |clause| {
                        clauses += 1;
                        let was = |claim: u32| {
                            (slot[claim as usize] < before).then(|| value[claim as usize] == 1)
                        };
                        let mut left = clause.iter().filter(|&&(claim, _)| was(claim).is_none());
                        let (Some(&(claim, wanted)), None) = (left.next(), left.next()) else {
                            return;
                        };
                        let met = |&(other, way): &(u32, bool)| was(other) == Some(way);
                        if clause.iter().any(met)
                            || (falls_only && wanted)
                            || value[claim as usize] != 0
                            || both[claim as usize]
                        {
                            return;
                        }
                        if gives.iter().any(|g| g.0 == claim) {
                            // Asked twice by the rule: given by the first of the two.
                            return;
                        }
                        gives.push((claim, wanted, with.all.len() as u32));
                        let others = clause.iter().map(|&(other, _)| other);
                        with.all.extend(others.filter(|&other| other != claim));
                    });
                    // An edge asks one thing.
                    if falls_only && clauses > 1 {
                        with.all.truncate(kept);
                        continue;
                    }
                    // A rule that asks several things may give one and be broken by what is
                    // certain in another, or ask two that do not go together: it gives
                    // nothing then, and is read where it does not hold.
                    if clauses > 1 && !gives.is_empty() {
                        let is = |claim: u32, wanted: bool| match value[claim as usize] {
                            0 => gives
                                .iter()
                                .find(|g| g.0 == claim)
                                .is_none_or(|g| g.1 == wanted),
                            held => (held == 1) == wanted,
                        };
                        let mut holds = true;
                        each_clause(what, &mut scratch, |clause| {
                            holds &= clause.iter().any(|&(claim, wanted)| is(claim, wanted));
                        });
                        if !holds {
                            with.all.truncate(kept);
                            continue;
                        }
                    }
                    for (claim, wanted, by) in gives {
                        let at = claim as usize;
                        value[at] = if wanted { 1 } else { 2 };
                        slot[at] = settled.len() as u32;
                        settled.push(claim);
                        on.at.push(on.all.len() as u32);
                        on.all.push(rule);
                        with.at.push(by);
                    }
                }
                before = settled.len() as u32;
            }
        }
        on.at.push(on.all.len() as u32);
        with.at.push(with.all.len() as u32);
        // What says nothing but what is certain. The statements that hold a claim as
        // known do, one way only; and, where rules are followed, a firm rule whose claims
        // are all settled and are as it asks. Such a rule names a settled claim: only
        // those are read.
        let so =
            |&(claim, wanted): &(u32, bool)| value[claim as usize] == if wanted { 1 } else { 2 };
        let is_settled = |&node: &u32| value.get(node as usize).is_some_and(|&is| is != 0);
        let mut fact = vec![false; host.items.len()];
        for &(_, at) in &stating {
            fact[at as usize] = true;
        }
        if given {
            let mut scratch: Vec<(u32, bool)> = vec![];
            let named = settled.iter().flat_map(|&claim| {
                let (from, to) = (from[claim as usize], from[claim as usize + 1]);
                naming[from as usize..to as usize].iter().copied()
            });
            for rule in named {
                if fact[rule as usize] || !names.part(rule).iter().all(is_settled) {
                    continue;
                }
                let mut holds = true;
                let what = &host.items[rule as usize].what;
                let asks = each_clause(what, &mut scratch, |clause| {
                    holds &= clause.iter().any(so);
                });
                fact[rule as usize] = asks && holds;
            }
        }
        Certain {
            value,
            slot,
            settled,
            stated,
            on,
            with,
            fact,
            names,
        }
    }
}

/// What some claims follow from ([`behind`]), each list in rising order.
struct Behind {
    /// The statements and rules.
    items: Vec<u32>,
    /// The claims, those asked for among them, each given by those statements and rules.
    claims: Vec<u32>,
    /// The other claims these name: a rule may give several, and names the others where it
    /// is read for one. Nothing is read for them.
    named: Vec<u32>,
}

/// What these claims follow from. Walked back from what gives each claim ([`Certain`]); a
/// claim that is not settled follows from nothing, and is there by its name.
fn behind(
    host: &Theory,
    slot: &[u32],
    on: &Lists,
    with: &Lists,
    claims: impl IntoIterator<Item = u32>,
) -> Behind {
    let mut seen: BTreeSet<u32> = claims.into_iter().collect();
    let mut next: Vec<u32> = seen.iter().copied().collect();
    let (mut items, mut named): (Vec<u32>, Vec<u32>) = (vec![], vec![]);
    while let Some(claim) = next.pop() {
        let at = slot[claim as usize];
        if at == u32::MAX {
            continue;
        }
        items.extend(on.part(at));
        for &item in on.part(at) {
            named.extend(claims_of(&host.items[item as usize].what));
        }
        next.extend(with.part(at).iter().filter(|&&other| seen.insert(other)));
    }
    for all in [&mut items, &mut named] {
        all.sort_unstable();
        all.dedup();
    }
    named.retain(|claim| !seen.contains(claim));
    Behind {
        items,
        claims: seen.into_iter().collect(),
        named,
    }
}

/// The claims a statement or a rule names, and not its choices.
fn claims_of(what: &What) -> impl Iterator<Item = u32> + '_ {
    atoms(what).filter_map(|atom| match atom {
        Atom::Claim(claim) => Some(claim),
        Atom::Pick(..) => None,
    })
}

/// The statements and rules that these claims follow from in a theory a call was read
/// into, when the theory's own firm rules give them from what it states as known: none
/// for a claim that is not certain there. What the call added is not read.
pub(super) fn giving(theory: &Theory, claims: &BTreeSet<u32>) -> Vec<u32> {
    let certain = Certain::of(theory, Certainty::Given, false);
    let Certain { slot, on, with, .. } = &certain;
    behind(theory, slot, on, with, claims.iter().copied()).items
}

/// The parts of a host's theory: claims and choices that a chain of statements and rules
/// links, with those statements and rules. A claim that is certain links nothing: it is
/// in a part of its own with what is said of it, and of it and other such claims, that
/// does not go without saying.
#[derive(Debug)]
#[cfg_attr(not(feature = "harness"), allow(dead_code))]
pub(super) struct Parts {
    /// The part of each claim, then of each choice.
    part: Vec<u32>,
    /// The claims and choices of each part, numbered as in `part`, in rising order.
    members: Lists,
    /// The statements and rules of each part, in the host's order.
    items: Lists,
    /// The claims that are certain and that the statements and rules of each part name, in
    /// rising order: the part is read with what they follow from.
    cited: Lists,
    /// Per claim: 1 that it is certain, 2 that it is certain it does not hold, 0 that it
    /// is not settled. A claim that is settled links nothing.
    value: Vec<u8>,
    /// Where each such claim stands among them, `u32::MAX` for any other: what is kept
    /// of each is laid end to end in that order.
    slot: Vec<u32>,
    /// What each such claim comes from ([`Certain`]): the statements that hold it as
    /// known, or the rule that gives it; and the other claims by which that rule does.
    on: Lists,
    with: Lists,
    /// The claims that a claim the host states as known gives by itself, one rule away:
    /// those whose rule gives them by it. None for a claim that rules give.
    gives: Lists,
    /// The statements and rules that could give each such claim as it is, whether they do
    /// or not, in the host's order: all that names it but for what speaks of it the other
    /// way.
    could: Lists,
    /// Per statement and rule of the host, whether it says nothing that is not certain:
    /// what holds a claim as known, and a firm rule between claims that are certain,
    /// which holds as they are. Such a one is of no part, and is read where what follows
    /// from it is.
    fact: Vec<bool>,
    /// The parts whose statements and rules name each such claim, by claim.
    citing: Vec<(u32, u32)>,
    /// The parts that say more than that a claim is held as known ([`Parts::stated`]).
    stated: Vec<u32>,
    /// A rule of the host names no claim and no choice (a count over an empty list): it is
    /// in no part, and no call names it. Such a host is read whole.
    loose: bool,
}

/// A list for each part, laid end to end: most parts have none, and a host has as many
/// parts as it has corners.
#[derive(Debug)]
struct Lists {
    /// Where the list of each part begins, and where the last ends.
    at: Vec<u32>,
    all: Vec<u32>,
}

impl Lists {
    /// From pairs of a part and one of its own, in rising order.
    fn of(parts: usize, pairs: &[(u32, u32)]) -> Lists {
        let mut at = vec![0u32; parts + 1];
        for &(part, _) in pairs {
            at[part as usize + 1] += 1;
        }
        for part in 0..parts {
            at[part + 1] += at[part];
        }
        Lists {
            at,
            all: pairs.iter().map(|&(_, one)| one).collect(),
        }
    }

    /// From each one with its part, the parts in any order: within a part, they stay in
    /// the order given.
    fn sorted(parts: usize, of: impl Iterator<Item = (u32, u32)> + Clone) -> Lists {
        let mut at = vec![0u32; parts + 1];
        for (part, _) in of.clone() {
            at[part as usize + 1] += 1;
        }
        for part in 0..parts {
            at[part + 1] += at[part];
        }
        let mut fill = at.clone();
        let mut all = vec![0u32; at[parts] as usize];
        for (part, one) in of {
            all[fill[part as usize] as usize] = one;
            fill[part as usize] += 1;
        }
        Lists { at, all }
    }

    fn part(&self, part: u32) -> &[u32] {
        &self.all[self.at[part as usize] as usize..self.at[part as usize + 1] as usize]
    }

    /// How many parts there are, empty ones included.
    fn count(&self) -> usize {
        self.at.len() - 1
    }
}

/// The parts that were not found to hold together on their own ([`Parts::judge`]).
#[derive(Default)]
pub(super) struct Judged {
    /// Proved not to hold together.
    pub(super) torn: BTreeSet<u32>,
    /// Not settled within the limits: nothing is known of them.
    pub(super) open: BTreeSet<u32>,
}

/// The host's statements and rules a call was answered on.
pub(super) struct Reach {
    /// The call's theory before the call: the parts it reaches.
    pub(super) theory: Theory,
    /// Where each statement or rule of `theory` stands in the host's.
    pub(super) items: Vec<u32>,
}

/// A literal names its claim or its choice by the fingerprint of the name and values: two
/// literals of two theories are the same when those match, with the same value and sign.
#[cfg(feature = "harness")]
fn same_lit(a: &Lit, b: &Lit) -> bool {
    a.holds == b.holds
        && a.declaration == b.declaration
        && match (a.atom, b.atom) {
            (Atom::Claim(_), Atom::Claim(_)) => true,
            (Atom::Pick(_, value), Atom::Pick(_, other)) => value == other,
            _ => false,
        }
}

#[cfg(feature = "harness")]
fn same_lits(a: &[Lit], b: &[Lit]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(a, b)| same_lit(a, b))
}

/// The same statement or rule in two theories, whatever its rank and its name in each.
#[cfg(feature = "harness")]
fn same_statement(host: &Theory, a: &What, other: &Theory, b: &What) -> bool {
    match (a, b) {
        (What::Statement { lit, .. }, What::Statement { lit: other, .. }) => same_lit(lit, other),
        (What::Domain(a), What::Domain(b)) => {
            host.choices[*a as usize].declaration == other.choices[*b as usize].declaration
        }
        (What::Rule { body: a, .. }, What::Rule { body: b, .. }) => match (a, b) {
            (
                Body::If { when, then, any },
                Body::If {
                    when: w,
                    then: t,
                    any: other,
                },
            ) => any == other && same_lits(when, w) && same_lits(then, t),
            (Body::Never(a), Body::Never(b)) | (Body::Any(a), Body::Any(b)) => same_lits(a, b),
            (
                Body::Count { min, max, of },
                Body::Count {
                    min: least,
                    max: most,
                    of: other,
                },
            ) => (min, max) == (least, most) && same_lits(of, other),
            _ => false,
        },
        _ => false,
    }
}

fn root(parent: &mut [u32], mut node: u32) -> u32 {
    while parent[node as usize] != node {
        let above = parent[node as usize];
        parent[node as usize] = parent[above as usize];
        node = above;
    }
    node
}

impl Parts {
    fn node(host: &Theory, atom: Atom) -> u32 {
        match atom {
            Atom::Claim(i) => i,
            Atom::Pick(choice, _) => host.claims.len() as u32 + choice,
        }
    }

    #[cfg(test)]
    pub(super) fn of(host: &Theory) -> Parts {
        Self::cut(host, Certainty::Given)
    }

    /// The parts of a host when what is certain, and links nothing, is this.
    pub(super) fn cut(host: &Theory, certainty: Certainty) -> Parts {
        let claims = host.claims.len();
        let nodes = claims + host.choices.len();
        let Certain {
            value,
            slot,
            settled: sure,
            stated: known,
            on,
            with,
            fact,
            names: naming,
        } = Certain::of(host, certainty, true);
        let settled = |node: u32| value.get(node as usize).is_some_and(|&is| is != 0);
        let mut parent: Vec<u32> = (0..nodes as u32).collect();
        // The claim or choice by which each item is of its part, and what it names that
        // is certain.
        let mut by: Vec<u32> = Vec::with_capacity(host.items.len());
        let mut names: Vec<(u32, u32)> = vec![];
        let mut loose = false;
        for (at, &fact) in fact.iter().enumerate() {
            if fact {
                // What says nothing that is not certain is of no part: it is read
                // wherever what it gives is named.
                by.push(u32::MAX);
                continue;
            }
            let named = naming.part(at as u32);
            // What is certain links nothing; claims that are so are linked among
            // themselves by what names nothing else and is not certain itself.
            let apart = named.iter().any(|&node| !settled(node));
            let mut first = u32::MAX;
            for &node in named {
                if apart && settled(node) {
                    continue;
                }
                let node = root(&mut parent, node);
                if first == u32::MAX {
                    first = node;
                    continue;
                }
                // The lower root stays, and is the root of the two from here on.
                let (low, high) = (first.min(node), first.max(node));
                parent[high as usize] = low;
                first = low;
            }
            loose |= first == u32::MAX;
            let certain = named.iter().filter(|&&node| settled(node));
            names.extend(certain.map(|&node| (first, node)));
            by.push(first);
        }
        // Roots are not kept across the loop above: read them again once every link is in.
        let mut part = vec![u32::MAX; nodes];
        let mut count = 0u32;
        for node in 0..nodes as u32 {
            let at = root(&mut parent, node) as usize;
            if part[at] == u32::MAX {
                part[at] = count;
                count += 1;
            }
            part[node as usize] = part[at];
        }
        let each = (0..nodes as u32).map(|node| (part[node as usize], node));
        let members = Lists::sorted(count as usize, each);
        let own = by.iter().enumerate().filter(|&(_, &by)| by != u32::MAX);
        let each = own.map(|(at, &by)| (part[by as usize], at as u32));
        let items = Lists::sorted(count as usize, each);
        // What each claim that is stated gives: what gives a claim, the other way round.
        let by_stated = (0..sure.len() as u32).flat_map(|at| {
            let (slot, sure) = (&slot, &sure);
            let by = with.part(at).iter().map(|&other| slot[other as usize]);
            by.filter(|&other| (other as usize) < known)
                .map(move |other| (other, sure[at as usize]))
        });
        let gives = Lists::sorted(sure.len(), by_stated);
        // What could give each settled claim as it is.
        let mut could: Vec<(u32, u32)> = vec![];
        for (at, item) in host.items.iter().enumerate() {
            if sure.is_empty() || !naming.part(at as u32).iter().any(|&node| settled(node)) {
                continue;
            }
            each_way(&item.what, |claim, gives| {
                let is = value[claim as usize];
                if is != 0 && gives.is_none_or(|holds| holds == (is == 1)) {
                    could.push((slot[claim as usize], at as u32));
                }
            });
        }
        let could = Lists::sorted(sure.len(), could.iter().copied());
        names.retain(|&(of, _)| of != u32::MAX);
        for (of, _) in names.iter_mut() {
            *of = part[*of as usize];
        }
        names.sort_unstable();
        names.dedup();
        // The parts whose own statements and rules name each such claim.
        let mut citing: Vec<(u32, u32)> = names.iter().map(|&(of, claim)| (claim, of)).collect();
        citing.sort_unstable();
        let cited = Lists::of(count as usize, &names);
        let stated = (0..count)
            .filter(|&part| !items.part(part).is_empty())
            .collect();
        Parts {
            part,
            members,
            items,
            cited,
            value,
            slot,
            on,
            with,
            gives,
            could,
            fact,
            citing,
            stated,
            loose,
        }
    }

    /// The part of each statement and rule of the host, `None` for one that is in no part.
    pub(super) fn part_of_items(&self, host: &Theory) -> Vec<Option<u32>> {
        let mut of = vec![None; host.items.len()];
        for part in 0..self.count() as u32 {
            for &item in self.items.part(part) {
                of[item as usize] = Some(part);
            }
        }
        of
    }

    /// The claims that are certain, each with whether it holds.
    pub(super) fn certain(&self) -> impl Iterator<Item = (u32, bool)> + '_ {
        let all = self.value.iter().enumerate();
        all.filter(|&(_, &is)| is != 0)
            .map(|(claim, &is)| (claim as u32, is == 1))
    }

    /// Whether something that could give this claim as it is is not among the statements
    /// and rules read: whether the claim can do without what it follows from is then not
    /// known. What speaks of it the other way cannot give it, and is no matter.
    fn given_beyond(&self, claim: u32, read: &[u32]) -> bool {
        let at = self.slot[claim as usize];
        let could = self.could.part(at).iter();
        could
            .into_iter()
            .any(|item| read.binary_search(item).is_err())
    }

    /// Whether a claim is certain: it links nothing.
    fn settled(&self, node: u32) -> bool {
        self.value.get(node as usize).is_some_and(|&is| is != 0)
    }

    /// Which of the parts `only`, or of every part, do not hold together on their own,
    /// and which the limits leave unsettled. One engine over all of them finds the ones
    /// that do not hold; what it leaves unsettled is read part by part, each on its own.
    pub(super) fn judge(
        &self,
        host: &Theory,
        only: Option<&BTreeSet<u32>>,
        limits: Limits,
    ) -> Judged {
        let mut judged = Judged::default();
        let alone = Query {
            why: vec![],
            repairs: 1,
            consequences: false,
        };
        let status = |theory: &Theory| theory.resolve(&alone, limits).status;
        let found = match only {
            None => {
                let part_of = self.part_of_items(host);
                let certain: Vec<(u32, bool)> = self.certain().collect();
                let read = |item: usize| part_of[item].is_some();
                super::engine::Engine::over(host, limits, read).torn_parts(&part_of, &certain)
            }
            Some(only) if only.is_empty() => return judged,
            Some(only) => self.take(host, only).and_then(|reach| {
                let part_of = self.part_of_reach(&reach, only);
                // The claims of what was taken that are certain, by their place in it.
                let names = reach.theory.claims.iter().enumerate();
                let certain: Vec<(u32, bool)> = names
                    .filter_map(|(here, name)| {
                        let is = self.value[*host.claim_at.get(name)? as usize];
                        (is != 0).then_some((here as u32, is == 1))
                    })
                    .collect();
                let read = |item: usize| part_of[item].is_some();
                super::engine::Engine::over(&reach.theory, limits, read)
                    .torn_parts(&part_of, &certain)
            }),
        };
        let unsettled: Vec<u32> = match found {
            Some((torn, open)) => {
                judged.torn.extend(torn);
                open.into_iter().collect()
            }
            None => match only {
                None => self.stated().collect(),
                Some(only) => only.iter().copied().collect(),
            },
        };
        for part in unsettled {
            let one = self.take(host, &BTreeSet::from([part]));
            match one.map(|reach| status(&reach.theory)) {
                Some(Status::Consistent) => {}
                Some(Status::Conflict | Status::Contradiction) => {
                    judged.torn.insert(part);
                }
                // Not settled, or not read: nothing is known of it.
                Some(Status::Open) | None => {
                    judged.open.insert(part);
                }
            }
        }
        judged
    }

    /// The claims and choices of a part, by name, in the order the host declared them.
    pub(super) fn names<'h>(
        &'h self,
        host: &'h Theory,
        part: u32,
    ) -> impl Iterator<Item = &'h str> + 'h {
        let claims = host.claims.len();
        self.members
            .part(part)
            .iter()
            .map(move |&node| match (node as usize).checked_sub(claims) {
                None => host.claims[node as usize].as_str(),
                Some(choice) => host.choices[choice].name.as_str(),
            })
    }

    /// A literal of a part to ask `why` of, which reads that part: its first claim, or a
    /// value of its first choice when it has no claim.
    pub(super) fn handle(&self, host: &Theory, part: u32) -> Option<String> {
        self.members
            .part(part)
            .first()
            .map(|&node| host.literal_of(node as usize))
    }

    /// The host holds a rule that is in no part: reading it by parts would leave that rule
    /// out, though it may be one that cannot hold.
    pub(super) fn loose(&self) -> bool {
        self.loose
    }

    /// How many parts there are, empty ones included.
    pub(super) fn count(&self) -> usize {
        self.items.count()
    }

    /// The parts that hold a statement or a rule, but for those that say only that a claim
    /// is held as known, one way: such a part holds together whatever the rest says, and
    /// there is nothing to read in it.
    pub(super) fn stated(&self) -> impl Iterator<Item = u32> + '_ {
        self.stated.iter().copied()
    }

    /// The part of the theory seen before, `old_host` cut into `old`, that is this part
    /// word for word: the same statements and rules in the same order, held with the same
    /// trust, on claims and choices of the same names and values, those of them that are
    /// certain being so the same way. What was found of the one is true of the other: a
    /// part takes from the rest of the host what is certain and nothing else, whatever it
    /// follows from; and their ranks in the two theories do not matter.
    #[cfg(feature = "harness")]
    pub(super) fn same_in(
        &self,
        host: &Theory,
        part: u32,
        old: &Parts,
        old_host: &Theory,
    ) -> Option<u32> {
        let items = self.items.part(part);
        let first = host.items.get(*items.first()? as usize)?;
        // A claim or a choice of the part itself: one it only cites is of another part.
        let own =
            atoms(&first.what).find(|&atom| self.part[Self::node(host, atom) as usize] == part);
        let node = match own? {
            Atom::Claim(i) => *old_host.claim_at.get(&host.claims[i as usize])?,
            Atom::Pick(choice, _) => {
                let name = &host.choices[choice as usize].name;
                old_host.claims.len() as u32 + *old_host.choice_at.get(name)?
            }
        };
        let there = old.part[node as usize];
        let old_items = old.items.part(there);
        let is = |of: &Parts, atom: Atom| match atom {
            Atom::Claim(claim) => of.value[claim as usize],
            Atom::Pick(..) => 0,
        };
        let same = items.len() == old_items.len()
            && items.iter().zip(old_items).all(|(&now, &then)| {
                let (now, then) = (&host.items[now as usize], &old_host.items[then as usize]);
                let certain = atoms(&now.what).zip(atoms(&then.what));
                now.trust == then.trust
                    && same_statement(host, &now.what, old_host, &then.what)
                    && { certain }.all(|(now, then)| is(self, now) == is(old, then))
            });
        same.then_some(there)
    }

    /// The part of each statement and rule of `reach`, taken from the parts `taken`: `None`
    /// for one that is only lent to them.
    pub(super) fn part_of_reach(&self, reach: &Reach, taken: &BTreeSet<u32>) -> Vec<Option<u32>> {
        let mut of: Vec<(u32, u32)> = taken
            .iter()
            .flat_map(|&part| self.items.part(part).iter().map(move |&at| (at, part)))
            .collect();
        of.sort_unstable();
        reach
            .items
            .iter()
            .map(|at| {
                of.binary_search_by_key(at, |&(item, _)| item)
                    .ok()
                    .map(|found| of[found].1)
            })
            .collect()
    }

    /// The parts a request names: the part of each claim and choice among the `names` it
    /// mentions ([`super::mentioned`]). A claim
    /// that is certain is another matter. Only mentioned, it names none, and is read as
    /// certain ([`Parts::cited_by`]), as where a rule of the host cites it. Asked about
    /// ([`super::asked`]), it names its own part and every part that names it; and, when
    /// the host states it as known, the parts that name a claim it gives by itself: what
    /// an observation rules out is part of what is asked of it. What follows from a claim
    /// that rules give is not: that may be all of the host, and says nothing of why the
    /// claim is so.
    #[cfg(feature = "harness")]
    pub(super) fn named(
        &self,
        host: &Theory,
        names: &BTreeSet<String>,
        asked: &BTreeSet<String>,
    ) -> BTreeSet<u32> {
        let mut parts = BTreeSet::new();
        let citing = |claim: u32| {
            let from = self.citing.partition_point(|&(c, _)| c < claim);
            let citing = self.citing[from..].iter();
            citing
                .take_while(move |&&(c, _)| c == claim)
                .map(|&(_, part)| part)
        };
        for name in names {
            if let Some(&claim) = host.claim_at.get(name) {
                match (self.settled(claim), asked.contains(name)) {
                    (false, _) => {
                        parts.insert(self.part[claim as usize]);
                    }
                    (true, true) => {
                        parts.insert(self.part[claim as usize]);
                        parts.extend(citing(claim));
                        for &of in self.gives.part(self.slot[claim as usize]) {
                            parts.extend(citing(of));
                        }
                    }
                    (true, false) => {}
                }
            }
            if let Some(&choice) = host.choice_at.get(name) {
                parts.insert(self.part[host.claims.len() + choice as usize]);
            }
        }
        parts
    }

    /// The statements and rules of no part that could give, as it is, a claim that is
    /// certain and that a request asks about, in rising order: they are read with it, so
    /// that the answer says what the claim needs.
    #[cfg(feature = "harness")]
    pub(super) fn asked_of(&self, host: &Theory, asked: &BTreeSet<String>) -> Vec<u32> {
        let asked = self.settled_among(host, asked);
        let could = asked
            .iter()
            .flat_map(|&claim| self.could.part(self.slot[claim as usize]));
        let mut facts: Vec<u32> = could
            .copied()
            .filter(|&at| self.fact[at as usize])
            .collect();
        facts.sort_unstable();
        facts.dedup();
        facts
    }

    /// The claims that are certain among these names, in rising order. Those a request
    /// mentions it cites, as a rule of the host would; one it asks about is read with its
    /// part besides ([`Parts::named`]).
    #[cfg(feature = "harness")]
    pub(super) fn settled_among(&self, host: &Theory, names: &BTreeSet<String>) -> Vec<u32> {
        let claims = names.iter().filter_map(|name| host.claim_at.get(name));
        let mut settled: Vec<u32> = claims.copied().filter(|&c| self.settled(c)).collect();
        settled.sort_unstable();
        settled
    }

    /// These parts of the host as a theory of their own ([`Parts::take_with`]).
    pub(super) fn take(&self, host: &Theory, parts: &BTreeSet<u32>) -> Option<Reach> {
        self.take_with(host, parts, &[], &[])
    }

    /// These parts of the host as a theory of their own: same names, same statements and
    /// rules in the same order, same room left to grow. With them come the claims they
    /// name that are certain, each with the statements and rules it follows from, and
    /// likewise the claims `cited` besides, and those that `more`, statements and rules
    /// of no part, name.
    pub(super) fn take_with(
        &self,
        host: &Theory,
        parts: &BTreeSet<u32>,
        cited: &[u32],
        more: &[u32],
    ) -> Option<Reach> {
        let of_parts = |own: &'_ Lists| -> Vec<u32> {
            let all = parts.iter().flat_map(|&part| own.part(part));
            all.copied().collect()
        };
        let mut from = of_parts(&self.cited);
        from.extend(cited);
        for &item in more {
            from.extend(claims_of(&host.items[item as usize].what));
        }
        let behind = behind(host, &self.slot, &self.on, &self.with, from);
        let (mut nodes, mut items) = (of_parts(&self.members), of_parts(&self.items));
        nodes.extend(behind.claims.iter().chain(&behind.named));
        items.extend(behind.items);
        items.extend(more);
        for all in [&mut nodes, &mut items] {
            all.sort_unstable();
            // A claim cited by one part taken may be of another.
            all.dedup();
        }
        // The host may itself be a part of more, which says so of its own claims.
        let certain = behind.claims.iter().copied().filter(|&c| self.settled(c));
        let beyond: Vec<u32> = certain
            .filter(|&claim| host.elsewhere.contains(&claim) || self.given_beyond(claim, &items))
            .collect();

        let first_choice = host.claims.len() as u32;
        let claims = nodes.partition_point(|&n| n < first_choice);
        let (old_claims, old_choices) = nodes.split_at(claims);
        // An atom outside the parts taken would mean the parts are wrong: no answer then.
        let lost = std::cell::Cell::new(false);
        let place = |found: Result<usize, usize>| {
            found.unwrap_or_else(|_| {
                lost.set(true);
                0
            }) as u32
        };
        let moved = |atom: Atom| match atom {
            Atom::Claim(i) => Atom::Claim(place(old_claims.binary_search(&i))),
            Atom::Pick(choice, value) => Atom::Pick(
                place(old_choices.binary_search(&(first_choice + choice))),
                value,
            ),
        };
        let lit = |l: &Lit| Lit {
            atom: moved(l.atom),
            ..*l
        };
        let lits = |of: &[Lit]| of.iter().map(lit).collect::<Vec<Lit>>();

        let mut theory = Theory::new();
        let mut names = Vec::with_capacity(old_claims.len());
        let mut declarations = Vec::with_capacity(old_claims.len());
        for (new, &old) in old_claims.iter().enumerate() {
            let name = host.claims[old as usize].clone();
            theory.claim_at.insert(name.clone(), new as u32);
            names.push(name);
            declarations.push(host.claim_declarations[old as usize]);
        }
        let mut choices = Vec::with_capacity(old_choices.len());
        for (new, &old) in old_choices.iter().enumerate() {
            let choice = host.choices[(old - first_choice) as usize].clone();
            theory.choice_at.insert(choice.name.clone(), new as u32);
            choices.push(choice);
        }
        let kept: Vec<Item> = items
            .iter()
            .map(|&at| {
                let item = &host.items[at as usize];
                let what = match &item.what {
                    What::Statement { said, lit: l } => What::Statement {
                        said: *said,
                        lit: lit(l),
                    },
                    What::Domain(choice) => match moved(Atom::Pick(*choice, 0)) {
                        Atom::Pick(choice, _) => What::Domain(choice),
                        Atom::Claim(_) => What::Domain(*choice),
                    },
                    What::Rule { number, name, body } => What::Rule {
                        number: *number,
                        name: name.clone(),
                        body: match body {
                            Body::If { when, then, any } => Body::If {
                                when: lits(when),
                                then: lits(then),
                                any: *any,
                            },
                            Body::Never(of) => Body::Never(lits(of)),
                            Body::Any(of) => Body::Any(lits(of)),
                            Body::Count { min, max, of } => Body::Count {
                                min: *min,
                                max: *max,
                                of: lits(of),
                            },
                        },
                    },
                };
                Item {
                    what,
                    trust: item.trust,
                    origin: item.origin,
                }
            })
            .collect();
        // What the call may add is what the host has left: the same refusals, in the same
        // words, as on the whole host.
        theory.cap = Sizes {
            claims: names.len() + (host.cap.claims - host.claims.len()),
            choices: choices.len() + (host.cap.choices - host.choices.len()),
            items: kept.len() + (host.cap.items - host.items.len()),
            ..host.cap
        };
        theory.floor = host.floor;
        theory.gives_elsewhere = host.items.len() > kept.len()
            && host
                .items
                .iter()
                .any(|item| item.origin == Origin::Host && item.trust.is_some());
        theory.rules = host.rules;
        theory.counted = host.counted;
        theory.encoded = host.encoded;
        let here = beyond
            .iter()
            .filter_map(|claim| old_claims.binary_search(claim).ok());
        theory.elsewhere = here.map(|at| at as u32).collect();
        theory.claims = Arc::new(names);
        theory.claim_declarations = Arc::new(declarations);
        theory.choices = Arc::new(choices);
        theory.items = Arc::new(kept);
        (!lost.get()).then_some(Reach { theory, items })
    }
}

impl Theory {
    /// A literal on a claim or a choice, the choices counted after the claims: the claim,
    /// or a value of the choice.
    pub(super) fn literal_of(&self, node: usize) -> String {
        match node.checked_sub(self.claims.len()) {
            None => self.claims[node].clone(),
            Some(choice) => {
                // A choice has a value at least: it is declared with one or more.
                let choice = &self.choices[choice];
                format!("{}={}", choice.name, choice.values[0])
            }
        }
    }
}

#[cfg(feature = "harness")]
impl Theory {
    /// The same claims, choices, statements and rules, with the same room left.
    pub(super) fn same_as(&self, other: &Theory) -> bool {
        fn same<T: PartialEq>(a: &Arc<T>, b: &Arc<T>) -> bool {
            Arc::ptr_eq(a, b) || a == b
        }
        same(&self.items, &other.items)
            && same(&self.claims, &other.claims)
            && same(&self.choices, &other.choices)
            && (self.rules, self.counted, self.encoded)
                == (other.rules, other.counted, other.encoded)
            && (self.cap, self.floor) == (other.cap, other.floor)
            && self.speaker == other.speaker
            && self.gives_elsewhere == other.gives_elsewhere
            && self.elsewhere == other.elsewhere
    }

    /// A name the call declared though the host has it: the call reached a part of the host
    /// that was not handed to it.
    pub(super) fn redeclares(&self, host: &Theory, claims: usize, choices: usize) -> bool {
        let taken =
            |name: &String| host.claim_at.contains_key(name) || host.choice_at.contains_key(name);
        self.claims[claims..].iter().any(taken)
            || self.choices[choices..].iter().any(|c| taken(&c.name))
    }

    pub(super) fn sizes(&self) -> (usize, usize, usize) {
        (self.claims.len(), self.choices.len(), self.items.len())
    }
}
