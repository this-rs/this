//! A theory read from a graph, and from the part of it a call reaches.
//!
//! A store of claims is a graph already: nodes that stand for claims, edges that say one
//! cannot hold without another, that two cannot both hold, or that one is a reason for
//! another. [`Graph`] is what a host says of its store, four questions; [`theory_around`]
//! follows the edges from the nodes a call names and reads nothing else. The part it reads
//! is closed: everything a chain of edges, or a shared name, links to those nodes is in it,
//! so the answer on that part is the answer the call would get on the part of the whole
//! theory it reaches.
//!
//! A claim the store holds as known ends such a chain. It is the same in every scenario,
//! so what cites it is read with it and not with everything else that cites it: a fact a
//! thousand claims rest on is read once by a call about one of them, and its other edges
//! are not followed.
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

    /// The edges that reach a node and carry a rule, with the node each leaves: read from
    /// the node itself. Where a claim cites a fact that a thousand edges leave, this is
    /// what brings the one edge between them without reading the thousand.
    fn links_to(&self, node: Self::Node) -> Vec<(Self::Node, Link)>;

    /// How many edges of any kind leave or reach a node, when the store can tell without
    /// reading them. A claim held as known is not read where it is only cited; when few
    /// edges touch it they are read all the same, to know whether everything that names
    /// the claim is in the part: what is said of the claim is then said of the whole
    /// store. Without this, that is never known of a claim that is only cited.
    ///
    /// This is asked of every claim a call cites: a count that walks the edges costs what
    /// not reading them saves. A store that can only count that way had better not say.
    fn degree(&self, _node: Self::Node) -> Option<usize> {
        None
    }
}

/// Up to this many edges at a claim held as known and only cited, they are read to know
/// whether all of them are in the part ([`Graph::degree`]).
const FEW: usize = 16;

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

/// What a call's names reach in a graph ([`reach`]), each node and each edge read from the
/// graph once.
struct Reach<N> {
    /// The nodes of the parts the names are in, each with its claim and how it holds it:
    /// everything they say is read.
    own: BTreeMap<N, (usize, Standing)>,
    /// The nodes of the claims those parts cite and the store holds as known. Of such a
    /// claim only that it is known is read, and none of its other edges.
    cited: BTreeMap<N, (usize, Standing)>,
    /// The name of each claim met, by the number its nodes carry.
    names: Vec<String>,
    /// The edges that leave a node of the first kind, and those that reach one from a node
    /// of the second: an edge between two claims that are only cited is of neither part.
    edges: Vec<(N, N, Link)>,
    /// The claims held as known that the store says more of than is read: one that is
    /// only cited, unless its few edges all reach what is read; one that is named, when
    /// an edge links it to a claim that is not read.
    beyond: BTreeSet<String>,
}

/// How the edges of a node that is read are followed.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Going {
    /// A claim that is not held as known: every edge, a claim held as known ending it.
    On,
    /// A claim held as known: only to other such claims.
    AmongKnown,
    /// A claim held as known that the call asks about: every edge.
    Everywhere,
}

/// What is read of a name: its nodes that stand for a claim, each with how it holds it,
/// whether the store holds the claim as known (one of them at least does), and whether
/// those nodes were taken.
struct Named<N> {
    nodes: Vec<(N, Standing)>,
    known: bool,
    taken: bool,
    /// An edge links a claim that is read to this one, held as known.
    cited: bool,
    /// The call asks about this claim: held as known or not, every edge is followed.
    asked: bool,
}

/// The names and nodes a call has met. A node is read from the graph once: what it stands
/// for is kept, and that it stands for nothing as well.
struct Names<'g, G: Graph> {
    graph: &'g G,
    seen: Vec<(String, Named<G::Node>)>,
    at: BTreeMap<String, usize>,
    /// The number of the name of each node read, or that the node stands for no claim.
    read: BTreeMap<G::Node, Option<usize>>,
}

impl<G: Graph> Names<'_, G> {
    /// The number of a name. Met for the first time, its nodes are read; `met` is a node
    /// of that name whose claim was just read, which is not read again.
    fn named(&mut self, name: String, met: Option<(G::Node, Standing)>) -> usize {
        if let Some(&slot) = self.at.get(&name) {
            // A node that bears the name and that the graph did not give for it.
            if let Some((node, standing)) = met {
                self.read.insert(node, Some(slot));
                let named = &mut self.seen[slot].1;
                named.nodes.push((node, standing));
                named.known |= standing == Standing::Known;
            }
            return slot;
        }
        let slot = self.seen.len();
        let mut found = self.graph.named(&name);
        if let Some((node, _)) = met {
            if !found.contains(&node) {
                found.push(node);
            }
        }
        let (mut nodes, mut known) = (vec![], false);
        for node in found {
            let standing = match met {
                Some((same, standing)) if same == node => Some(standing),
                // Read before, under another name or as no claim: it is not of this one.
                _ if self.read.contains_key(&node) => continue,
                _ => self.graph.claim(node).map(|(_, standing)| standing),
            };
            self.read.insert(node, standing.map(|_| slot));
            if let Some(standing) = standing {
                known |= standing == Standing::Known;
                nodes.push((node, standing));
            }
        }
        let named = Named {
            nodes,
            known,
            taken: false,
            cited: false,
            asked: false,
        };
        self.at.insert(name.clone(), slot);
        self.seen.push((name, named));
        slot
    }

    /// The number of the name of a node, read the first time it is met; `None` for a node
    /// that stands for no claim.
    fn node(&mut self, node: G::Node) -> Option<usize> {
        if let Some(&read) = self.read.get(&node) {
            return read;
        }
        match self.graph.claim(node) {
            Some((name, standing)) => Some(self.named(name, Some((node, standing)))),
            None => {
                self.read.insert(node, None);
                None
            }
        }
    }
}

/// From the nodes of these names, every node an edge links to one already found, either
/// way, and every node that bears the name of one already found. A claim held as known is
/// where that stops: reached from a claim that is not, it is cited and nothing more; and
/// from one that is named, only the edges to other claims held as known are followed, since
/// an edge to any other claim is of that claim's part. From one that is `asked` about,
/// every edge is followed: the call is about all that names it.
fn reach<G: Graph>(
    graph: &G,
    names: &BTreeSet<String>,
    asked: &BTreeSet<String>,
) -> Reach<G::Node> {
    let mut own: BTreeMap<G::Node, (usize, Standing)> = BTreeMap::new();
    let mut cited: BTreeMap<G::Node, (usize, Standing)> = BTreeMap::new();
    let mut edges: Vec<(G::Node, G::Node, Link)> = vec![];
    // The edges that reach a node read in full from one that is only cited.
    let mut from_cited: Vec<(G::Node, G::Node, Link)> = vec![];
    // Claims held as known and read in full, each with a neighbour that was not taken.
    let mut left: Vec<(G::Node, G::Node)> = vec![];
    // The nodes to go on from, each with how its edges are followed.
    let mut next: VecDeque<(G::Node, Going)> = VecDeque::new();
    let mut met = Names {
        graph,
        seen: vec![],
        at: BTreeMap::new(),
        read: BTreeMap::new(),
    };
    // Two nodes of one name are one claim: what is said of either is said of it.
    let take = |slot: usize,
                named: &mut Named<G::Node>,
                own: &mut BTreeMap<G::Node, (usize, Standing)>,
                next: &mut VecDeque<(G::Node, Going)>| {
        named.taken = true;
        let going = match (named.known, named.asked) {
            (false, _) => Going::On,
            (true, false) => Going::AmongKnown,
            (true, true) => Going::Everywhere,
        };
        for &(node, standing) in &named.nodes {
            if own.insert(node, (slot, standing)).is_none() {
                next.push_back((node, going));
            }
        }
    };
    let cite = |slot: usize,
                named: &mut Named<G::Node>,
                cited: &mut BTreeMap<G::Node, (usize, Standing)>| {
        named.cited = true;
        let nodes = named.nodes.iter();
        cited.extend(nodes.map(|&(node, standing)| (node, (slot, standing))));
    };
    for name in names {
        let slot = met.named(name.clone(), None);
        let named = &mut met.seen[slot].1;
        named.asked = asked.contains(name);
        if named.known && !named.asked {
            // Mentioned and not asked about: read as known, as where a claim of the
            // store cites it. None of its edges is followed.
            cite(slot, named, &mut cited);
        } else {
            take(slot, named, &mut own, &mut next);
        }
    }
    while let Some((node, going)) = next.pop_front() {
        let leaving = graph.links_from(node);
        edges.extend(leaving.iter().map(|&(other, link)| (node, other, link)));
        let leaving = leaving
            .into_iter()
            .map(|(other, link)| (other, link, false));
        let reaching = graph.links_to(node).into_iter();
        for (other, link, back) in leaving.chain(reaching.map(|(other, link)| (other, link, true)))
        {
            // Found already: its name was taken.
            if own.contains_key(&other) {
                continue;
            }
            let found = going == Going::On && cited.contains_key(&other);
            if !found {
                let Some(slot) = met.node(other) else {
                    continue;
                };
                let named = &mut met.seen[slot].1;
                match (going, named.known) {
                    (Going::Everywhere, _) | (Going::On, false) | (Going::AmongKnown, true) => {
                        take(slot, named, &mut own, &mut next);
                        continue;
                    }
                    (Going::AmongKnown, false) => {
                        left.push((node, other));
                        continue;
                    }
                    // Every node of the name: the claim is declared where the store first
                    // has it, and only what holds it as known is stated.
                    (Going::On, true) => cite(slot, named, &mut cited),
                }
            }
            // Cited, and it stays so: the edge that leaves the node is already kept, the
            // one that reaches it is kept here, the node it leaves not being read.
            if back {
                from_cited.push((other, node, link));
            }
        }
    }
    cited.retain(|node, _| !own.contains_key(node));
    // An edge from a node that was cited and then taken is among those that leave it.
    edges.extend(
        from_cited
            .into_iter()
            .filter(|(from, _, _)| cited.contains_key(from)),
    );
    let mut beyond: BTreeSet<String> = BTreeSet::new();
    beyond.extend(
        left.iter()
            .filter(|(_, other)| !own.contains_key(other))
            .filter_map(|(node, _)| own.get(node).map(|&(slot, _)| met.seen[slot].0.clone())),
    );
    // What a node outside what is read stands for, read once here as well.
    let mut outside: BTreeMap<G::Node, bool> = BTreeMap::new();
    for (name, named) in &met.seen {
        if named.taken || !named.cited {
            continue;
        }
        // Every node of the name holds the claim as known, few edges touch them, and each
        // reaches what is read: nothing else in the store names the claim.
        let mut apart = |other: G::Node| match met.read.get(&other) {
            Some(read) => read.is_none(),
            None => *outside
                .entry(other)
                .or_insert_with(|| graph.claim(other).is_none()),
        };
        let nodes = || named.nodes.iter().map(|&(node, _)| node);
        let edges: Option<usize> = nodes().map(|node| graph.degree(node)).sum();
        let known = |&(_, standing): &(G::Node, Standing)| standing == Standing::Known;
        let closed = edges.is_some_and(|edges| edges <= FEW)
            && named.nodes.iter().all(known)
            && nodes().all(|node| {
                let out = graph.links_from(node).into_iter();
                out.chain(graph.links_to(node))
                    .all(|(other, _)| own.contains_key(&other) || apart(other))
            });
        if !closed {
            beyond.insert(name.clone());
        }
    }
    Reach {
        own,
        cited,
        names: met.seen.into_iter().map(|(name, _)| name).collect(),
        edges,
        beyond,
    }
}

/// The nodes these names reach: the nodes so named, then every node an edge links to one
/// already found, either way, and every node that bears the name of one already found, a
/// claim held as known ending the chain. With them, the nodes that hold as known a claim
/// they cite.
pub fn reached<G: Graph>(graph: &G, names: &BTreeSet<String>) -> BTreeSet<G::Node> {
    let Reach { own, cited, .. } = reach(graph, names, names);
    let known = cited
        .into_iter()
        .filter(|&(_, (_, standing))| standing == Standing::Known);
    own.into_keys().chain(known.map(|(node, _)| node)).collect()
}

/// The theory of the part of the graph these names reach, and how many nodes it holds: the
/// statements and rules of [`theory_of`] over the whole graph that are of that part, in the
/// same order, with what holds as known the claims they cite. Every name is taken as
/// asked about ([`theory_for`]): from a claim held as known that is named, every edge is
/// followed.
pub fn theory_around<G: Graph>(
    graph: &G,
    names: &BTreeSet<String>,
) -> Result<(Theory, usize), String> {
    theory_for(graph, names, names)
}

/// [`theory_around`] for a call: `names` are the claims it mentions ([`mentioned`]),
/// `asked` those it asks about ([`asked`]). A claim held as known that the call only
/// mentions is read as known and alone, none of its edges followed; one it asks about,
/// with everything that names it.
pub fn theory_for<G: Graph>(
    graph: &G,
    names: &BTreeSet<String>,
    asked: &BTreeSet<String>,
) -> Result<(Theory, usize), String> {
    let Reach {
        own,
        cited,
        names,
        mut edges,
        beyond,
    } = reach(graph, names, asked);
    let mut theory = Theory::new();
    let mut claims: BTreeMap<G::Node, Lit> = BTreeMap::new();
    let mut read = 0;
    let mut nodes = own
        .iter()
        .map(|(&node, &held)| (node, held, true))
        .peekable();
    let mut others = cited
        .iter()
        .map(|(&node, &held)| (node, held, false))
        .peekable();
    // Both in rising order: a claim is declared at its first node, as on the whole graph.
    loop {
        let next = match (nodes.peek(), others.peek()) {
            (Some(a), Some(b)) if a.0 < b.0 => nodes.next(),
            (_, Some(_)) => others.next(),
            (Some(_), None) => nodes.next(),
            (None, None) => None,
        };
        let Some((node, (slot, standing), mine)) = next else {
            break;
        };
        let lit = theory.claim(&names[slot])?;
        claims.insert(node, lit);
        match standing {
            Standing::Known => theory.known(lit)?,
            Standing::Assumed(trust) if mine => theory.assume(lit, trust)?,
            // Cited only: that the claim is also assumed is said in its own part.
            Standing::Assumed(_) => continue,
        };
        read += 1;
    }
    // The edges read, in the order of the whole graph. One that leaves what is read for a
    // node that is not, or that stands for no claim, is of no part read here.
    edges.sort_unstable();
    for (node, other, link) in edges {
        let (Some(&from), Some(&to)) = (claims.get(&node), claims.get(&other)) else {
            continue;
        };
        match link {
            Link::Requires => theory.rule(Rule::when([from]).then([to]))?,
            Link::Excludes => theory.excludes(from, to)?,
            Link::Supports(trust) => theory.rule(Rule::when([from]).then([to]).trusted(trust))?,
        };
    }
    for name in &beyond {
        let claim = theory.claim(name)?;
        theory.named_elsewhere(claim)?;
    }
    Ok((theory, read))
}
