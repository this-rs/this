//! What a bound call can reach. A host's statements and rules fall into parts that share no
//! claim and no choice: nothing in one part bears on another. A call is answered on the
//! parts its own names reach, as if they were the whole host, and on nothing else. The work
//! of a call then follows what the call is about, not the size of the host.
use super::*;
use std::collections::BTreeSet;

/// The parts of a host's theory: claims and choices that a chain of statements and rules
/// links, with those statements and rules.
#[derive(Debug)]
pub(super) struct Parts {
    /// The part of each claim, then of each choice.
    part: Vec<u32>,
    /// The claims and choices of each part, numbered as in `part`, in rising order.
    members: Vec<Vec<u32>>,
    /// The statements and rules of each part, in the host's order.
    items: Vec<Vec<u32>>,
    /// A rule of the host names no claim and no choice (a count over an empty list): it is
    /// in no part, and no call names it. Such a host is read whole.
    loose: bool,
}

/// The host's statements and rules a call was answered on.
pub(super) struct Reach {
    /// The call's theory before the call: the parts it reaches.
    pub(super) theory: Theory,
    /// Where each statement or rule of `theory` stands in the host's.
    pub(super) items: Vec<u32>,
}

fn atoms<'a>(what: &'a What) -> Box<dyn Iterator<Item = Atom> + 'a> {
    match what {
        What::Statement { lit, .. } => Box::new(std::iter::once(lit.atom)),
        What::Domain(choice) => Box::new(std::iter::once(Atom::Pick(*choice, 0))),
        What::Rule { body, .. } => {
            let (a, b): (&[Lit], &[Lit]) = match body {
                Body::If { when, then, .. } => (when, then),
                Body::Never(of) | Body::Any(of) | Body::Count { of, .. } => (of, &[]),
            };
            Box::new(a.iter().chain(b).map(|l| l.atom))
        }
    }
}

/// A literal names its claim or its choice by the fingerprint of the name and values: two
/// literals of two theories are the same when those match, with the same value and sign.
fn same_lit(a: &Lit, b: &Lit) -> bool {
    a.holds == b.holds
        && a.declaration == b.declaration
        && match (a.atom, b.atom) {
            (Atom::Claim(_), Atom::Claim(_)) => true,
            (Atom::Pick(_, value), Atom::Pick(_, other)) => value == other,
            _ => false,
        }
}

fn same_lits(a: &[Lit], b: &[Lit]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(a, b)| same_lit(a, b))
}

/// The same statement or rule in two theories, whatever its rank and its name in each.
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
        let nodes = host.claims.len() + host.choices.len();
        let mut parent: Vec<u32> = (0..nodes as u32).collect();
        for item in host.items.iter() {
            let mut linked = atoms(&item.what).map(|atom| Self::node(host, atom));
            let Some(first) = linked.next() else {
                continue;
            };
            let mut first = root(&mut parent, first);
            for other in linked {
                let other = root(&mut parent, other);
                // The lower root stays, and is the root of the two from here on.
                let (low, high) = (first.min(other), first.max(other));
                parent[high as usize] = low;
                first = low;
            }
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
        let mut loose = false;
        for (at, item) in host.items.iter().enumerate() {
            match atoms(&item.what).next() {
                Some(atom) => items[part[Self::node(host, atom) as usize] as usize].push(at as u32),
                None => loose = true,
            }
        }
        Parts {
            part,
            members,
            items,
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

    /// The host holds a rule that is in no part: reading it by parts would leave that rule
    /// out, though it may be one that cannot hold.
    pub(super) fn loose(&self) -> bool {
        self.loose
    }

    /// How many parts there are, empty ones included.
    pub(super) fn count(&self) -> usize {
        self.items.len()
    }

    /// The parts that hold a statement or a rule.
    pub(super) fn stated(&self) -> impl Iterator<Item = u32> + '_ {
        (0..self.items.len() as u32).filter(|&part| !self.items[part as usize].is_empty())
    }

    /// The part of the theory seen before, `old_host` cut into `old`, that is this part
    /// word for word: the same statements and rules in the same order, held with the same
    /// trust, on claims and choices of the same names and values. What was found of the
    /// one is true of the other; their ranks in the two theories do not matter.
    pub(super) fn same_in(
        &self,
        host: &Theory,
        part: u32,
        old: &Parts,
        old_host: &Theory,
    ) -> Option<u32> {
        let items = &self.items[part as usize];
        let first = host.items.get(*items.first()? as usize)?;
        let node = match atoms(&first.what).next()? {
            Atom::Claim(i) => *old_host.claim_at.get(&host.claims[i as usize])?,
            Atom::Pick(choice, _) => {
                let name = &host.choices[choice as usize].name;
                old_host.claims.len() as u32 + *old_host.choice_at.get(name)?
            }
        };
        let there = old.part[node as usize];
        let old_items = &old.items[there as usize];
        let same = items.len() == old_items.len()
            && items.iter().zip(old_items).all(|(&now, &then)| {
                let (now, then) = (&host.items[now as usize], &old_host.items[then as usize]);
                now.trust == then.trust && same_statement(host, &now.what, old_host, &then.what)
            });
        same.then_some(there)
    }

    /// The part of each statement and rule of `reach`, taken from the parts `taken`.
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

    /// The parts a request names.
    pub(super) fn named(&self, host: &Theory, request: &Value) -> BTreeSet<u32> {
        let mut parts = BTreeSet::new();
        for name in super::mentioned(request) {
            if let Some(&claim) = host.claim_at.get(&name) {
                parts.insert(self.part[claim as usize]);
            }
            if let Some(&choice) = host.choice_at.get(&name) {
                parts.insert(self.part[host.claims.len() + choice as usize]);
            }
        }
        parts
    }

    /// These parts of the host as a theory of their own: same names, same statements and
    /// rules in the same order, same room left to grow.
    pub(super) fn take(&self, host: &Theory, parts: &BTreeSet<u32>) -> Option<Reach> {
        let mut nodes: Vec<u32> = parts
            .iter()
            .flat_map(|&p| self.members[p as usize].iter().copied())
            .collect();
        nodes.sort_unstable();
        let mut items: Vec<u32> = parts
            .iter()
            .flat_map(|&p| self.items[p as usize].iter().copied())
            .collect();
        items.sort_unstable();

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
        theory.claims = Arc::new(names);
        theory.claim_declarations = Arc::new(declarations);
        theory.choices = Arc::new(choices);
        theory.items = Arc::new(kept);
        (!lost.get()).then_some(Reach { theory, items })
    }
}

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
