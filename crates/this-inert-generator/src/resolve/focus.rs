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
        for (at, item) in host.items.iter().enumerate() {
            if let Some(atom) = atoms(&item.what).next() {
                items[part[Self::node(host, atom) as usize] as usize].push(at as u32);
            }
        }
        Parts {
            part,
            members,
            items,
        }
    }

    /// The parts that hold a statement or a rule.
    pub(super) fn stated(&self) -> impl Iterator<Item = u32> + '_ {
        (0..self.items.len() as u32).filter(|&part| !self.items[part as usize].is_empty())
    }

    /// The parts a request names.
    pub(super) fn named(&self, host: &Theory, request: &Value) -> BTreeSet<u32> {
        let mut nodes = BTreeSet::new();
        Self::names(host, request, &mut nodes);
        nodes.iter().map(|&n| self.part[n as usize]).collect()
    }

    /// Every name a request can hold is one of its strings, keys included: a literal is
    /// written `name`, `!name`, `choice=value` or `!choice=value`.
    fn names(host: &Theory, request: &Value, nodes: &mut BTreeSet<u32>) {
        let mut name = |text: &str| {
            let Ok(name) = name_of(text) else {
                return;
            };
            if let Some(&claim) = host.claim_at.get(&name) {
                nodes.insert(claim);
            }
            if let Some(&choice) = host.choice_at.get(&name) {
                nodes.insert(host.claims.len() as u32 + choice);
            }
        };
        let mut word = |text: &str| {
            name(text);
            let body = text.trim_start();
            let body = body.strip_prefix('!').unwrap_or(body);
            name(body);
            if let Some((choice, _)) = body.split_once('=') {
                name(choice);
            }
        };
        let mut left = vec![request];
        while let Some(value) = left.pop() {
            match value {
                Value::String(text) => word(text),
                Value::Array(values) => left.extend(values),
                Value::Object(fields) => {
                    for (key, value) in fields {
                        word(key);
                        left.push(value);
                    }
                }
                _ => {}
            }
        }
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
