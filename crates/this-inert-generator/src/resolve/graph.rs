//! A theory read from a graph, and from the part of it a call reaches.
//!
//! A store of claims is a graph already: nodes that stand for claims, edges that say one
//! cannot hold without another, that two cannot both hold, or that one is a reason for
//! another. [`Graph`] is what a host says of its store, four questions; [`theory_around`]
//! follows the edges from the nodes a call names and reads nothing else. The part it reads
//! is closed: everything a chain of edges, or a shared name, links to those nodes is in it,
//! so the answer on that part is the answer the call would get on the part of the whole
//! theory it reaches.
use super::*;
use std::collections::{BTreeSet, VecDeque};

/// How a claim is held.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Standing {
    /// Never given up: a dated fact, a measure that can be run again.
    Known,
    /// Held until it conflicts, and given up at this price.
    Assumed(u32),
}

/// What an edge says of the claim it leaves and the one it reaches.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Link {
    /// The first cannot hold without the second.
    Requires,
    /// The two cannot both hold.
    Excludes,
    /// The first is a reason for the second, as far as that inference is trusted.
    Supports(u32),
}

/// A store of claims, as a host describes its own.
pub trait Graph {
    type Node: Copy + Ord;

    /// The nodes of this name. A name that is no node's names nothing.
    fn named(&self, name: &str) -> Vec<Self::Node>;

    /// The claim a node stands for and how it is held; `None` for a node that stands for
    /// no claim, which is then read as if it were not there.
    fn claim(&self, node: Self::Node) -> Option<(String, Standing)>;

    /// The edges that leave a node and carry a rule, with the node each reaches.
    fn links_from(&self, node: Self::Node) -> Vec<(Self::Node, Link)>;

    /// The nodes from which such an edge reaches this one.
    fn linked_from(&self, node: Self::Node) -> Vec<Self::Node>;
}

/// The theory of these nodes: what each claims, then the edges between them, node by node
/// in rising order. An edge to a node that is not among them is left out.
pub fn theory_of<G: Graph>(
    graph: &G,
    nodes: impl IntoIterator<Item = G::Node>,
) -> Result<Theory, String> {
    let nodes: BTreeSet<G::Node> = nodes.into_iter().collect();
    let mut theory = Theory::new();
    let mut claims: BTreeMap<G::Node, Lit> = BTreeMap::new();
    for &node in &nodes {
        let Some((name, standing)) = graph.claim(node) else {
            continue;
        };
        let lit = theory.claim(&name)?;
        match standing {
            Standing::Known => theory.known(lit)?,
            Standing::Assumed(trust) => theory.assume(lit, trust)?,
        };
        claims.insert(node, lit);
    }
    for (&node, &from) in &claims {
        let mut links = graph.links_from(node);
        links.sort_unstable();
        for (other, link) in links {
            let Some(&to) = claims.get(&other) else {
                continue;
            };
            match link {
                Link::Requires => theory.rule(Rule::when([from]).then([to]))?,
                Link::Excludes => theory.excludes(from, to)?,
                Link::Supports(trust) => {
                    theory.rule(Rule::when([from]).then([to]).trusted(trust))?
                }
            };
        }
    }
    Ok(theory)
}

/// The nodes these names reach: the nodes so named, then every node an edge links to one
/// already found, either way, and every node that bears the name of one already found.
pub fn reached<G: Graph>(graph: &G, names: &BTreeSet<String>) -> BTreeSet<G::Node> {
    let mut found: BTreeSet<G::Node> = BTreeSet::new();
    let mut next: VecDeque<G::Node> = VecDeque::new();
    let mut called: BTreeSet<String> = BTreeSet::new();
    let take = |node: G::Node, found: &mut BTreeSet<G::Node>, next: &mut VecDeque<G::Node>| {
        if !found.contains(&node) && graph.claim(node).is_some() {
            found.insert(node);
            next.push_back(node);
        }
    };
    for name in names {
        if called.insert(name.clone()) {
            for node in graph.named(name) {
                take(node, &mut found, &mut next);
            }
        }
    }
    while let Some(node) = next.pop_front() {
        let out = graph.links_from(node).into_iter().map(|(other, _)| other);
        for other in out.chain(graph.linked_from(node)) {
            take(other, &mut found, &mut next);
        }
        // Two nodes of one name are one claim: what is said of either is said of it.
        if let Some((name, _)) = graph.claim(node) {
            if called.insert(name.clone()) {
                for other in graph.named(&name) {
                    take(other, &mut found, &mut next);
                }
            }
        }
    }
    found
}

/// The theory of the part of the graph these names reach, and how many nodes it holds.
pub fn theory_around<G: Graph>(
    graph: &G,
    names: &BTreeSet<String>,
) -> Result<(Theory, usize), String> {
    let found = reached(graph, names);
    Ok((theory_of(graph, found.iter().copied())?, found.len()))
}
