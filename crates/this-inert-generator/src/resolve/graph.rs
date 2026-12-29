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

    /// The nodes from which such an edge reaches this one.
    fn linked_from(&self, node: Self::Node) -> Vec<Self::Node> {
        let reaching = self.links_to(node).into_iter();
        reaching.map(|(other, _)| other).collect()
    }

    /// How many edges of any kind leave or reach a node, when the store can tell without
    /// reading them. A claim held as known is not read where it is only cited; when few
    /// edges touch it they are read all the same, to know whether everything that names
    /// the claim is in the part: what is said of the claim is then said of the whole
    /// store. Without this, that is never known of a claim that is only cited.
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

/// What a call's names reach in a graph ([`reach`]).
struct Reach<N> {
    /// The nodes of the parts the names are in: everything they say is read.
    own: BTreeSet<N>,
    /// The nodes of the claims those parts cite and the store holds as known. Of such a
    /// claim only that it is known is read, and none of its other edges.
    cited: BTreeSet<N>,
    /// The nodes of the first kind that an edge links to one of the second.
    citing: BTreeSet<N>,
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

/// What is read of a name: its nodes that stand for a claim, whether the store holds the
/// claim as known (one of them at least is), and whether those nodes were taken.
struct Named<N> {
    nodes: Vec<N>,
    known: bool,
    taken: bool,
    /// An edge links a claim that is read to this one, held as known.
    cited: bool,
    /// The call asks about this claim: held as known or not, every edge is followed.
    asked: bool,
}

struct Names<'g, G: Graph> {
    graph: &'g G,
    seen: BTreeMap<String, Named<G::Node>>,
}

impl<G: Graph> Names<'_, G> {
    /// `met` is a node of that name whose standing was just read: it is not read again.
    fn of(&mut self, name: String, met: Option<(G::Node, Standing)>) -> &mut Named<G::Node> {
        let graph = self.graph;
        self.seen.entry(name).or_insert_with_key(|name| {
            let mut known = false;
            let mut nodes = graph.named(name);
            nodes.retain(|&node| {
                let standing = match met {
                    Some((same, standing)) if same == node => Some(standing),
                    _ => graph.claim(node).map(|(_, standing)| standing),
                };
                known |= standing == Some(Standing::Known);
                standing.is_some()
            });
            Named {
                nodes,
                known,
                taken: false,
                cited: false,
                asked: false,
            }
        })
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
    let mut own: BTreeSet<G::Node> = BTreeSet::new();
    let mut cited: BTreeSet<G::Node> = BTreeSet::new();
    let mut citing: BTreeSet<G::Node> = BTreeSet::new();
    // Claims held as known and read in full, each with a neighbour that was not taken.
    let mut left: Vec<(G::Node, G::Node)> = vec![];
    // The nodes to go on from, each with how its edges are followed.
    let mut next: VecDeque<(G::Node, Going)> = VecDeque::new();
    let mut names_of = Names {
        graph,
        seen: BTreeMap::new(),
    };
    // Two nodes of one name are one claim: what is said of either is said of it.
    let take = |named: &mut Named<G::Node>,
                own: &mut BTreeSet<G::Node>,
                next: &mut VecDeque<(G::Node, Going)>| {
        if std::mem::replace(&mut named.taken, true) {
            return;
        }
        let going = match (named.known, named.asked) {
            (false, _) => Going::On,
            (true, false) => Going::AmongKnown,
            (true, true) => Going::Everywhere,
        };
        for &node in &named.nodes {
            if own.insert(node) {
                next.push_back((node, going));
            }
        }
    };
    for name in names {
        let named = names_of.of(name.clone(), None);
        named.asked = asked.contains(name);
        if named.known && !named.asked {
            // Mentioned and not asked about: read as known, as where a claim of the
            // store cites it. None of its edges is followed.
            cited.extend(named.nodes.iter().copied());
            named.cited = true;
        } else {
            take(named, &mut own, &mut next);
        }
    }
    while let Some((node, going)) = next.pop_front() {
        let out = graph.links_from(node).into_iter().map(|(other, _)| other);
        for other in out.chain(graph.linked_from(node)) {
            // Found already: its name was taken, or it is cited and stays so.
            if own.contains(&other) {
                continue;
            }
            if going == Going::On && cited.contains(&other) {
                citing.insert(node);
                continue;
            }
            let Some((name, standing)) = graph.claim(other) else {
                continue;
            };
            let named = names_of.of(name, Some((other, standing)));
            match (going, named.known) {
                (Going::Everywhere, _) | (Going::On, false) | (Going::AmongKnown, true) => {
                    take(named, &mut own, &mut next)
                }
                // Every node of the name: the claim is declared where the store first
                // has it, and only what holds it as known is stated.
                (Going::On, true) => {
                    cited.extend(named.nodes.iter().copied());
                    citing.insert(node);
                    named.cited = true;
                }
                (Going::AmongKnown, false) => left.push((node, other)),
            }
        }
    }
    cited.retain(|node| !own.contains(node));
    let mut beyond: BTreeSet<String> = BTreeSet::new();
    let name_of = |node: G::Node| graph.claim(node).map(|(name, _)| name);
    beyond.extend(
        left.iter()
            .filter(|(_, other)| !own.contains(other))
            .filter_map(|&(node, _)| name_of(node)),
    );
    for (name, named) in &names_of.seen {
        if named.taken || !named.cited {
            continue;
        }
        // Every node of the name holds the claim as known, few edges touch them, and each
        // reaches what is read: nothing else in the store names the claim.
        let known = |&node: &G::Node| matches!(graph.claim(node), Some((_, Standing::Known)));
        let edges: Option<usize> = named.nodes.iter().map(|&node| graph.degree(node)).sum();
        let closed = edges.is_some_and(|edges| edges <= FEW)
            && named.nodes.iter().all(known)
            && named.nodes.iter().all(|&node| {
                let out = graph.links_from(node).into_iter().map(|(other, _)| other);
                out.chain(graph.linked_from(node))
                    .all(|other| own.contains(&other) || graph.claim(other).is_none())
            });
        if !closed {
            beyond.insert(name.clone());
        }
    }
    Reach {
        own,
        cited,
        citing,
        beyond,
    }
}

/// The nodes these names reach: the nodes so named, then every node an edge links to one
/// already found, either way, and every node that bears the name of one already found, a
/// claim held as known ending the chain. With them, the nodes that hold as known a claim
/// they cite.
pub fn reached<G: Graph>(graph: &G, names: &BTreeSet<String>) -> BTreeSet<G::Node> {
    let Reach { mut own, cited, .. } = reach(graph, names, names);
    let known = |node: &G::Node| matches!(graph.claim(*node), Some((_, Standing::Known)));
    own.extend(cited.into_iter().filter(known));
    own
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
        citing,
        beyond,
    } = reach(graph, names, asked);
    let mut theory = Theory::new();
    let mut claims: BTreeMap<G::Node, Lit> = BTreeMap::new();
    let mut read = 0;
    let mut nodes = own.iter().map(|&node| (node, true)).peekable();
    let mut others = cited.iter().map(|&node| (node, false)).peekable();
    // Both in rising order: a claim is declared at its first node, as on the whole graph.
    loop {
        let next = match (nodes.peek(), others.peek()) {
            (Some(a), Some(b)) if a.0 < b.0 => nodes.next(),
            (_, Some(_)) => others.next(),
            (Some(_), None) => nodes.next(),
            (None, None) => None,
        };
        let Some((node, mine)) = next else {
            break;
        };
        let Some((name, standing)) = graph.claim(node) else {
            continue;
        };
        let lit = theory.claim(&name)?;
        match standing {
            Standing::Known => theory.known(lit)?,
            Standing::Assumed(trust) if mine => theory.assume(lit, trust)?,
            // Cited only: that the claim is also assumed is said in its own part.
            Standing::Assumed(_) => {
                claims.insert(node, lit);
                continue;
            }
        };
        read += 1;
        claims.insert(node, lit);
    }
    // The edges that leave what is read in full, and those that reach it from what is only
    // cited: an edge between two claims that are only cited is of neither part.
    let mut edges: Vec<(G::Node, G::Node, Link)> = vec![];
    for &node in &own {
        if !claims.contains_key(&node) {
            continue;
        }
        let leaving = graph.links_from(node).into_iter();
        edges.extend(leaving.map(|(other, link)| (node, other, link)));
        if citing.contains(&node) {
            let reaching = graph.links_to(node).into_iter();
            let only_cited = reaching.filter(|(other, _)| cited.contains(other));
            edges.extend(only_cited.map(|(other, link)| (other, node, link)));
        }
    }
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
