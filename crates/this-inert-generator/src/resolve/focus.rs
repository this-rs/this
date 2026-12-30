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
use super::*;
use std::collections::BTreeSet;

/// The parts of a host's theory: claims and choices that a chain of statements and rules
/// links, with those statements and rules. A claim the host holds as known, one way only,
/// links nothing: it is in a part of its own with what is said of it alone, and of it and
/// other such claims.
#[derive(Debug)]
pub(super) struct Parts {
    /// The part of each claim, then of each choice.
    part: Vec<u32>,
    /// The claims and choices of each part, numbered as in `part`, in rising order.
    members: Vec<Vec<u32>>,
    /// The statements and rules of each part, in the host's order.
    items: Vec<Vec<u32>>,
    /// The claims held as known that the statements and rules of each part name, though
    /// they are of another part, in rising order.
    cited: Lists,
    /// What each part is read with besides its own: the statements that hold those claims
    /// as known, in the host's order.
    lent: Lists,
    /// Per statement and rule of the host, whether it holds as known a claim that links
    /// nothing: what is lent to the parts that name the claim.
    fact: Vec<bool>,
    /// Those statements, by claim.
    holds: Vec<(u32, u32)>,
    /// The parts that name each such claim besides its own, by claim.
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

    fn part(&self, part: u32) -> &[u32] {
        &self.all[self.at[part as usize] as usize..self.at[part as usize + 1] as usize]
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

    pub(super) fn of(host: &Theory) -> Parts {
        let claims = host.claims.len();
        let nodes = claims + host.choices.len();
        // How the host holds each claim as known: 1 that it holds, 2 that it does not.
        // Held both ways, a claim is not the same in every scenario: there is none.
        let mut held = vec![0u8; claims];
        for item in host.items.iter() {
            if let (None, What::Statement { lit, .. }) = (item.trust, &item.what) {
                if let Atom::Claim(claim) = lit.atom {
                    held[claim as usize] |= if lit.holds { 1 } else { 2 };
                }
            }
        }
        let settled = |node: u32| held.get(node as usize).is_some_and(|&h| h == 1 || h == 2);
        let mut parent: Vec<u32> = (0..nodes as u32).collect();
        // The claim or choice by which each item is of its part, and what it names besides
        // that is held as known.
        let mut by: Vec<u32> = Vec::with_capacity(host.items.len());
        let mut names: Vec<(u32, u32)> = vec![];
        let mut named: Vec<u32> = vec![];
        let mut loose = false;
        for item in host.items.iter() {
            named.clear();
            named.extend(atoms(&item.what).map(|atom| Self::node(host, atom)));
            // What is held as known links nothing; claims so held are linked among
            // themselves by what names nothing else.
            let apart = named.iter().any(|&node| !settled(node));
            let mut first = u32::MAX;
            for &node in &named {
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
            if apart {
                names.extend(
                    named
                        .iter()
                        .filter(|&&node| settled(node))
                        .map(|&node| (first, node)),
                );
            }
            by.push(first);
        }
        // Roots are not kept across the loop above: read them again once every link is in.
        let mut part = vec![u32::MAX; nodes];
        let mut members: Vec<Vec<u32>> = vec![];
        for node in 0..nodes as u32 {
            let at = root(&mut parent, node) as usize;
            if part[at] == u32::MAX {
                part[at] = members.len() as u32;
                members.push(vec![]);
            }
            part[node as usize] = part[at];
            members[part[at] as usize].push(node);
        }
        let mut items = vec![vec![]; members.len()];
        let mut fact = vec![false; host.items.len()];
        // The statements that hold each such claim as known, by claim.
        let mut holds: Vec<(u32, u32)> = vec![];
        for (at, (item, &by)) in host.items.iter().zip(&by).enumerate() {
            if by == u32::MAX {
                continue;
            }
            items[part[by as usize] as usize].push(at as u32);
            if let (None, What::Statement { lit, .. }) = (item.trust, &item.what) {
                if let Atom::Claim(claim) = lit.atom {
                    if settled(claim) {
                        fact[at] = true;
                        holds.push((claim, at as u32));
                    }
                }
            }
        }
        holds.sort_unstable();
        for (of, _) in names.iter_mut() {
            *of = part[*of as usize];
        }
        names.sort_unstable();
        names.dedup();
        let cited = Lists::of(members.len(), &names);
        let mut lent: Vec<(u32, u32)> = vec![];
        let mut citing = Vec::with_capacity(names.len());
        for &(of, claim) in &names {
            citing.push((claim, of));
            let from = holds.partition_point(|&(c, _)| c < claim);
            let holding = holds[from..].iter().take_while(|&&(c, _)| c == claim);
            lent.extend(holding.map(|&(_, at)| (of, at)));
        }
        lent.sort_unstable();
        let lent = Lists::of(members.len(), &lent);
        citing.sort_unstable();
        let says_more = |items: &Vec<u32>| items.iter().any(|&at| !fact[at as usize]);
        let stated = (0..items.len() as u32)
            .filter(|&part| says_more(&items[part as usize]))
            .collect();
        Parts {
            part,
            members,
            items,
            cited,
            lent,
            fact,
            holds,
            citing,
            stated,
            loose,
        }
    }

    /// The part of each statement and rule of the host, `None` for one that is in no part.
    pub(super) fn part_of_items(&self, host: &Theory) -> Vec<Option<u32>> {
        let mut of = vec![None; host.items.len()];
        for (part, items) in self.items.iter().enumerate() {
            for &item in items {
                of[item as usize] = Some(part as u32);
            }
        }
        of
    }

    /// Per statement and rule of the host, whether it is lent: it holds as known a claim
    /// that links nothing, and every part that names the claim is read with it.
    pub(super) fn facts(&self) -> &[bool] {
        &self.fact
    }

    /// The claims held as known that these parts are read with, when a statement or a rule
    /// that is not read with them names the claim too: what it says of the claim is not
    /// read. Whether something else gives the claim as well is then not known.
    fn named_beyond(&self, taken: &BTreeSet<u32>, cited: &[u32]) -> Vec<u32> {
        let mut claims: Vec<u32> = cited.to_vec();
        for &part in taken {
            claims.extend(self.cited.part(part));
            // Its own: the part of a claim held as known holds nothing else.
            let own = self.members[part as usize].iter();
            claims.extend(own.filter(|&&node| !self.holding(node).is_empty()));
        }
        claims.sort_unstable();
        claims.dedup();
        claims.retain(|&claim| {
            let from = self.citing.partition_point(|&(c, _)| c < claim);
            let mut citing = self.citing[from..].iter().take_while(|&&(c, _)| c == claim);
            // Its own part is read too when taken, and when it holds nothing but what
            // holds the claim as known, which is read wherever the claim is named.
            let home = self.part[claim as usize];
            let alone = self.items[home as usize].len() == self.holding(claim).len();
            !((alone || taken.contains(&home)) && citing.all(|(_, part)| taken.contains(part)))
        });
        claims
    }

    /// The statements that hold this claim as known, when it is one that links nothing.
    fn holding(&self, node: u32) -> &[(u32, u32)] {
        let from = self.holds.partition_point(|&(c, _)| c < node);
        let to = self.holds.partition_point(|&(c, _)| c <= node);
        &self.holds[from..to]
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
                super::engine::Engine::new(host, limits).torn_parts(
                    &part_of,
                    self.facts(),
                    self.count(),
                )
            }
            Some(only) if only.is_empty() => return judged,
            Some(only) => self.take(host, only).and_then(|reach| {
                let part_of = self.part_of_reach(&reach, only);
                let lent: Vec<bool> = reach
                    .items
                    .iter()
                    .map(|&at| self.facts()[at as usize])
                    .collect();
                super::engine::Engine::new(&reach.theory, limits).torn_parts(
                    &part_of,
                    &lent,
                    self.count(),
                )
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
        self.members[part as usize].iter().map(move |&node| {
            match (node as usize).checked_sub(claims) {
                None => host.claims[node as usize].as_str(),
                Some(choice) => host.choices[choice].name.as_str(),
            }
        })
    }

    /// A literal of a part to ask `why` of, which reads that part: its first claim, or a
    /// value of its first choice when it has no claim.
    pub(super) fn handle(&self, host: &Theory, part: u32) -> Option<String> {
        self.members[part as usize]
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
        self.items.len()
    }

    /// The parts that hold a statement or a rule, but for those that say only that a claim
    /// is held as known, one way: such a part holds together whatever the rest says, and
    /// there is nothing to read in it.
    pub(super) fn stated(&self) -> impl Iterator<Item = u32> + '_ {
        self.stated.iter().copied()
    }

    /// The part of the theory seen before, `old_host` cut into `old`, that is this part
    /// word for word: the same statements and rules in the same order, held with the same
    /// trust, on claims and choices of the same names and values, and read with the same
    /// claims held as known the same way. What was found of the one is true of the other;
    /// their ranks in the two theories do not matter.
    #[cfg(feature = "harness")]
    pub(super) fn same_in(
        &self,
        host: &Theory,
        part: u32,
        old: &Parts,
        old_host: &Theory,
    ) -> Option<u32> {
        let items = &self.items[part as usize];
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
        let (lent, old_lent) = (self.lent.part(part), old.lent.part(there));
        let old_items = &old.items[there as usize];
        let alike = |now: u32, then: u32| {
            let (now, then) = (&host.items[now as usize], &old_host.items[then as usize]);
            now.trust == then.trust && same_statement(host, &now.what, old_host, &then.what)
        };
        // The same number of its own and of what is lent, then one after the other in
        // the order each theory reads them. Most parts are lent nothing.
        let same = (items.len(), lent.len()) == (old_items.len(), old_lent.len())
            && match lent.is_empty() {
                true => items
                    .iter()
                    .zip(old_items)
                    .all(|(&now, &then)| alike(now, then)),
                false => {
                    let read = self.read(part).zip(old.read(there));
                    read.into_iter().all(|(now, then)| alike(now, then))
                }
            };
        same.then_some(there)
    }

    /// What a part is read with, in the host's order: its own statements and rules, and
    /// what is lent to it.
    #[cfg(feature = "harness")]
    fn read(&self, part: u32) -> impl Iterator<Item = u32> + '_ {
        let (own, lent) = (&self.items[part as usize], self.lent.part(part));
        let (mut a, mut b) = (0, 0);
        std::iter::from_fn(move || match (own.get(a), lent.get(b)) {
            (Some(&mine), Some(&other)) if mine < other => {
                a += 1;
                Some(mine)
            }
            (_, Some(&other)) => {
                b += 1;
                Some(other)
            }
            (Some(&mine), None) => {
                a += 1;
                Some(mine)
            }
            (None, None) => None,
        })
    }

    /// The part of each statement and rule of `reach`, taken from the parts `taken`: `None`
    /// for one that is only lent to them.
    pub(super) fn part_of_reach(&self, reach: &Reach, taken: &BTreeSet<u32>) -> Vec<Option<u32>> {
        let mut of: Vec<(u32, u32)> = taken
            .iter()
            .flat_map(|&part| self.items[part as usize].iter().map(move |&at| (at, part)))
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

    /// The parts a request names: the part of each claim and choice it mentions. A claim
    /// held as known is another matter: asked about ([`super::asked`]), it names its part
    /// and every part that names it; only mentioned, it names none, and is read as known
    /// ([`Parts::cited_by`]), as where a rule of the host cites it.
    #[cfg(feature = "harness")]
    pub(super) fn named(&self, host: &Theory, request: &Value) -> BTreeSet<u32> {
        let mut parts = BTreeSet::new();
        let asked = super::asked(request);
        for name in super::mentioned(request) {
            if let Some(&claim) = host.claim_at.get(&name) {
                match (self.holding(claim).is_empty(), asked.contains(&name)) {
                    (true, _) => {
                        parts.insert(self.part[claim as usize]);
                    }
                    (false, true) => {
                        parts.insert(self.part[claim as usize]);
                        let from = self.citing.partition_point(|&(c, _)| c < claim);
                        let citing = self.citing[from..].iter().take_while(|&&(c, _)| c == claim);
                        parts.extend(citing.map(|&(_, part)| part));
                    }
                    (false, false) => {}
                }
            }
            if let Some(&choice) = host.choice_at.get(&name) {
                parts.insert(self.part[host.claims.len() + choice as usize]);
            }
        }
        parts
    }

    /// The claims held as known that a request mentions, in rising order: it cites them,
    /// as a rule of the host would. One it asks about is read with its part besides
    /// ([`Parts::named`]).
    #[cfg(feature = "harness")]
    pub(super) fn cited_by(&self, host: &Theory, request: &Value) -> Vec<u32> {
        let mut cited: Vec<u32> = super::mentioned(request)
            .iter()
            .filter_map(|name| host.claim_at.get(name).copied())
            .filter(|&claim| !self.holding(claim).is_empty())
            .collect();
        cited.sort_unstable();
        cited
    }

    /// These parts of the host as a theory of their own ([`Parts::take_with`]).
    pub(super) fn take(&self, host: &Theory, parts: &BTreeSet<u32>) -> Option<Reach> {
        self.take_with(host, parts, &[])
    }

    /// These parts of the host as a theory of their own: same names, same statements and
    /// rules in the same order, same room left to grow. With them come the claims they
    /// name that the host holds as known, each with the statements that hold it so, and
    /// likewise the claims `cited` besides.
    pub(super) fn take_with(
        &self,
        host: &Theory,
        parts: &BTreeSet<u32>,
        cited: &[u32],
    ) -> Option<Reach> {
        let both = |own: &'_ [Vec<u32>], come: &'_ Lists, more: &mut dyn Iterator<Item = u32>| {
            let mut all: Vec<u32> = parts
                .iter()
                .flat_map(|&p| own[p as usize].iter().chain(come.part(p)).copied())
                .chain(more)
                .collect();
            all.sort_unstable();
            // A claim cited by one part taken may be of another.
            all.dedup();
            all
        };
        let nodes = both(&self.members, &self.cited, &mut cited.iter().copied());
        let holding = cited.iter().flat_map(|&claim| self.holding(claim));
        let items = both(&self.items, &self.lent, &mut holding.map(|&(_, at)| at));
        let beyond = self.named_beyond(parts, cited);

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
