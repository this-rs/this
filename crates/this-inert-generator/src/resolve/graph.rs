//! A theory read from a graph, and from the part of it a call reaches.
//!
//! A store of claims is a graph already: nodes that stand for claims, edges that say one
//! cannot hold without another, that two cannot both hold, or that one is a reason for
//! another. [`Graph`] is what a host says of its store, in four questions and two it may
//! leave unanswered; [`theory_around`] follows the edges from the nodes a call names and reads nothing else. The part it reads
//! is closed: everything a chain of edges, or a shared name, links to those nodes is in it,
//! so the answer on that part is the answer the call would get on the part of the whole
//! theory it reaches.
//!
//! A claim the store holds as known ends such a chain. It is the same in every scenario,
//! so what cites it is read with it and not with everything else that cites it: a fact a
//! thousand claims rest on is read once by a call about one of them, and its other edges
//! are not followed. So does a claim that falls because of one held as known: it is
//! excluded by it, or cannot hold without another that falls. That is told from the claim
//! itself, by what it needs; what cites it is read with what makes it fall, and not with
//! the thousand others that need it too.
//!
//! A claim that something held as known needs is as certain, but ends nothing here: only
//! reading all that reaches it would tell. In memory, where that is read once for every
//! call, it does (`ResolveTool::over`).
use super::*;
use std::collections::BTreeSet;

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

impl Link {
    /// The rule an edge carries, between the claims of its two nodes.
    fn say(self, theory: &mut Theory, from: Lit, to: Lit) -> Result<(), String> {
        match self {
            Link::Requires => theory.rule(Rule::when([from]).then([to]))?,
            Link::Excludes => theory.excludes(from, to)?,
            Link::Supports(trust) => theory.rule(Rule::when([from]).then([to]).trusted(trust))?,
        };
        Ok(())
    }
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

    /// The nodes that an edge saying the two cannot both hold leaves for this one, when the
    /// store can find those edges without reading the others that reach the node. A claim
    /// that something held as known excludes does not hold, and neither does what cannot
    /// hold without it: a call about one of a thousand such claims is read with what rules
    /// it out, and not with the thousand. This is asked of every claim met that is not held
    /// as known, before the edges that reach it are read; without an answer, they all are.
    /// Where few edges reach the node, reading them all at once costs less than looking for
    /// those: better then not to say.
    fn excluding(&self, _node: Self::Node) -> Option<Vec<Self::Node>> {
        None
    }

    /// How many edges that carry a rule reach a node, or more, when the store can tell
    /// without reading them. A claim held as known is not read where it is only cited; when few edges
    /// reach it they are read all the same, to know whether anything else in the store
    /// could give the claim: a claim that rests on it, or a reason for it. The answer
    /// then says of the claim what the whole store would. Without this, that is never
    /// known of a claim that is only cited. The edges that leave the node are no matter:
    /// what a fact gives, or rules out, does not give the fact.
    ///
    /// This is asked of every claim a call cites: a count that walks the edges costs what
    /// not reading them saves. A store that can only count that way had better not say.
    fn in_degree(&self, _node: Self::Node) -> Option<usize> {
        None
    }
}

/// Up to this many edges that reach a claim held as known and only cited, they are read to
/// know whether all that could give the claim is in the part ([`Graph::in_degree`]).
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
            link.say(&mut theory, from, to)?;
        }
    }
    Ok(theory)
}

/// An edge that carries a rule: the node it leaves, the one it reaches, and what it says.
/// In rising order, edges give their rules in the order of [`theory_of`].
type Edge<N> = (N, N, Link);

/// An edge with the places of the claims at its two ends.
type Line<N> = (Edge<N>, (usize, usize));

/// Which edges of a node: those that leave it, those that reach it, or, of these, those
/// that exclude its claim, with or without others.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Side {
    From,
    To,
    Excluding,
}

/// A node of a claim, with those of its edges that were read, each with the node at its
/// other end.
struct Holder<N> {
    node: N,
    standing: Standing,
    from: Option<Vec<(N, Link)>>,
    to: Option<Vec<(N, Link)>>,
    /// The edges that reach it and exclude its claim, when only they were read.
    excluding: Option<Vec<(N, Link)>>,
}

impl<N> Holder<N> {
    fn new(node: N, standing: Standing) -> Self {
        Holder {
            node,
            standing,
            from: None,
            to: None,
            excluding: None,
        }
    }

    /// The edges on this side, once read.
    fn ends(&self, side: Side) -> &[(N, Link)] {
        let read = match side {
            Side::From => self.from.as_deref(),
            Side::To => self.to.as_deref(),
            Side::Excluding => self.excluding.as_deref().or(self.to.as_deref()),
        };
        read.unwrap_or_default()
    }
}

/// A claim met in the graph, and what the call reads of it.
struct Met<N> {
    name: String,
    /// The nodes that stand for it.
    nodes: Vec<Holder<N>>,
    /// The store holds the claim as known: one of its nodes at least does.
    known: bool,
    /// What was found certain of it, once that was looked for.
    is: Option<Is<N>>,
    /// Where it stands among the claims of the walk under way ([`Reading::is`]).
    walked: Option<usize>,
    /// Its own statements are read, with all or some of what names it.
    own: Option<Going>,
    /// It is certain, and read with what it follows from.
    cited: bool,
}

/// What is certain of a claim, as a graph tells it ([`Reading::is`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Is<N> {
    /// The store holds it as known.
    Known,
    /// It does not hold: something held as known excludes it, or it cannot hold without a
    /// claim that does not. `after` is how many such steps there are at the least, and
    /// `by` the edge of the last, the first in the graph's order of those that give it in
    /// that many.
    Falls { after: u32, by: Line<N> },
    /// Neither: it is of a part of the store, and links what names it.
    Free,
}

/// How a claim that is certain is read, when it is not only cited: each way reads what the
/// one before does. One that is not certain is read with everything.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Going {
    /// With the other claims that are certain and tied to it by what is not: a reason, or
    /// a rule that does not hold as they are.
    Tied,
    /// And with every part that names it.
    Named,
    /// And with all that could give it as it is; and, for one held as known, with every
    /// part that names a claim it excludes by itself.
    Asked,
}

/// A graph as one call reads it: each node and each edge once, whatever is asked again.
/// Claims are called by their place in `met`.
struct Reading<'g, G: Graph> {
    graph: &'g G,
    met: Vec<Met<G::Node>>,
    at: BTreeMap<String, usize>,
    /// The claim of each node read, or that the node stands for none.
    read: BTreeMap<G::Node, Option<usize>>,
    /// Whether a node outside what is read stands for a claim.
    outside: BTreeMap<G::Node, bool>,
    /// The claims taken or cited, and those taken whose edges are still to follow.
    inside: Vec<usize>,
    next: Vec<(usize, Going)>,
    /// The edges read around the claims that are not certain.
    lines: Vec<Line<G::Node>>,
    /// Those read between two claims that are certain, each with how many times the graph
    /// has it.
    between: BTreeMap<Line<G::Node>, usize>,
    /// A node was met whose claim was met before without it: what was found of the claims
    /// may no longer be so.
    grown: bool,
}

impl<'g, G: Graph> Reading<'g, G> {
    fn new(graph: &'g G) -> Self {
        Reading {
            graph,
            // Most calls meet a handful of claims.
            met: Vec::with_capacity(16),
            at: BTreeMap::new(),
            read: BTreeMap::new(),
            outside: BTreeMap::new(),
            inside: vec![],
            next: vec![],
            lines: Vec::with_capacity(16),
            between: BTreeMap::new(),
            grown: false,
        }
    }

    /// The claim of this name. Met for the first time, its nodes are read; `met` is a node
    /// of that name whose claim was just read, which is not read again.
    fn named(&mut self, name: String, met: Option<(G::Node, Standing)>) -> usize {
        if let Some(&claim) = self.at.get(&name) {
            // A node that bears the name and that the graph did not give for it.
            if let Some((node, standing)) = met {
                self.read.insert(node, Some(claim));
                let claim = &mut self.met[claim];
                claim.nodes.push(Holder::new(node, standing));
                claim.known |= standing == Standing::Known;
                self.grown = true;
            }
            return claim;
        }
        let claim = self.met.len();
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
            self.read.insert(node, standing.map(|_| claim));
            if let Some(standing) = standing {
                known |= standing == Standing::Known;
                nodes.push(Holder::new(node, standing));
            }
        }
        self.at.insert(name.clone(), claim);
        self.met.push(Met {
            name,
            nodes,
            known,
            is: None,
            walked: None,
            own: None,
            cited: false,
        });
        claim
    }

    /// The claim of a node, read the first time it is met; `None` for a node that stands
    /// for no claim.
    fn claim(&mut self, node: G::Node) -> Option<usize> {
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

    /// Reads the edges on a side of the `nth` node of a claim, unless they were: how many
    /// there are ([`Reading::end`]). Those that exclude its claim are read alone when the
    /// graph can, and otherwise with all those that reach it.
    fn ends(&mut self, claim: usize, nth: usize, side: Side) -> usize {
        let graph = self.graph;
        let holder = &mut self.met[claim].nodes[nth];
        let node = holder.node;
        if side == Side::Excluding && holder.to.is_none() && holder.excluding.is_none() {
            let excludes = |nodes: Vec<G::Node>| {
                let ends = nodes.into_iter().map(|other| (other, Link::Excludes));
                ends.collect()
            };
            holder.excluding = graph.excluding(node).map(excludes);
        }
        match side {
            Side::From => {
                holder.from.get_or_insert_with(|| graph.links_from(node));
            }
            Side::Excluding if holder.excluding.is_some() => {}
            Side::To | Side::Excluding => {
                holder.to.get_or_insert_with(|| graph.links_to(node));
            }
        }
        holder.ends(side).len()
    }

    /// One of them: the node at its other end, and what it says.
    fn end(&self, claim: usize, nth: usize, side: Side, at: usize) -> (G::Node, Link) {
        self.met[claim].nodes[nth].ends(side)[at]
    }

    /// The first edge, in the graph's order, that excludes this claim and one the store
    /// holds as known.
    fn excluded(&mut self, claim: usize) -> Option<Line<G::Node>> {
        let mut first: Option<Line<G::Node>> = None;
        for nth in 0..self.met[claim].nodes.len() {
            let node = self.met[claim].nodes[nth].node;
            for (side, back) in [(Side::From, false), (Side::Excluding, true)] {
                for at in 0..self.ends(claim, nth, side) {
                    let (other, link) = self.end(claim, nth, side, at);
                    if link != Link::Excludes {
                        continue;
                    }
                    let Some(there) = self.claim(other) else {
                        continue;
                    };
                    let line = line((node, claim), link, (other, there), back);
                    let known = there != claim && self.met[there].known;
                    if known && first.is_none_or(|first| line < first) {
                        first = Some(line);
                    }
                }
            }
        }
        first
    }

    /// What is certain of a claim. Decided from the edges that leave it: what it cannot
    /// hold without, and what those claims cannot, step by step until something held as
    /// known excludes one. A claim that falls is then as far from what gives it as it is
    /// in the whole graph; for one that does not, all those claims are free as well, and
    /// of its part: the walk reads nothing that a call about the claim does not.
    fn is(&mut self, claim: usize) -> Is<G::Node> {
        if self.met[claim].known {
            return Is::Known;
        }
        if let Some(is) = self.met[claim].is {
            return is;
        }
        struct Walked<N> {
            claim: usize,
            depth: u32,
            /// How many steps it falls after, once that is known, and what gives it when
            /// that was found right here.
            falls: Option<(u32, Option<Line<N>>)>,
        }
        let walked = |claim: usize, depth: u32| Walked {
            claim,
            depth,
            falls: None,
        };
        let mut all: Vec<Walked<G::Node>> = Vec::with_capacity(16);
        all.push(walked(claim, 0));
        self.met[claim].walked = Some(0);
        // What each cannot hold without: its place among those walked, the edge, and the
        // place of what the edge reaches.
        let mut requires: Vec<(usize, Line<G::Node>, usize)> = vec![];
        // In how many steps the claim falls, as far as was read.
        let mut least = u32::MAX;
        let mut next = 0;
        while next < all.len() && all[next].depth < least {
            let (here, depth) = (all[next].claim, all[next].depth);
            next += 1;
            match self.met[here].is {
                Some(Is::Falls { after, by }) => {
                    all[next - 1].falls = Some((after, Some(by)));
                    least = least.min(depth + after);
                    continue;
                }
                Some(_) => continue,
                None => {}
            }
            if let Some(by) = self.excluded(here) {
                all[next - 1].falls = Some((1, Some(by)));
                least = least.min(depth + 1);
                continue;
            }
            for nth in 0..self.met[here].nodes.len() {
                let node = self.met[here].nodes[nth].node;
                for at in 0..self.ends(here, nth, Side::From) {
                    let (other, link) = self.end(here, nth, Side::From, at);
                    if link != Link::Requires {
                        continue;
                    }
                    let Some(there) = self.claim(other) else {
                        continue;
                    };
                    // What is known does not fall; what needs itself needs nothing.
                    if there == here || self.met[there].known {
                        continue;
                    }
                    let place = *self.met[there].walked.get_or_insert(all.len());
                    if place == all.len() {
                        all.push(walked(there, depth + 1));
                    }
                    let line = line((node, here), link, (other, there), false);
                    requires.push((next - 1, line, place));
                }
            }
        }
        for one in &all {
            self.met[one.claim].walked = None;
        }
        if least == u32::MAX {
            for one in all {
                self.met[one.claim].is.get_or_insert(Is::Free);
            }
            return Is::Free;
        }
        // From what falls to what cannot hold without it, the nearest first.
        requires.sort_unstable_by_key(|&(_, _, place)| place);
        let mut found: BTreeSet<(u32, usize)> = BTreeSet::new();
        for (place, one) in all.iter().enumerate() {
            found.extend(one.falls.map(|(after, _)| (after, place)));
        }
        while let Some((after, place)) = found.pop_first() {
            let from = requires.partition_point(|r| r.2 < place);
            for &(above, _, _) in requires[from..].iter().take_while(|r| r.2 == place) {
                if all[above].falls.is_none() {
                    all[above].falls = Some((after + 1, None));
                    found.insert((after + 1, above));
                }
            }
        }
        // The first edge that gives each in that many steps.
        let mut given: BTreeMap<usize, Line<G::Node>> = BTreeMap::new();
        for &(above, line, place) in &requires {
            let after = |place: usize| all[place].falls.map(|(after, _)| after);
            if after(place).is_some_and(|step| after(above) == Some(step + 1)) {
                let first = given.entry(above).or_insert(line);
                *first = line.min(*first);
            }
        }
        // Everything that near was read, so what is found that near is what the whole
        // graph gives; of what lies further, more could be nearer than was read.
        for (place, one) in all.iter().enumerate() {
            let Some((after, by)) = one.falls else {
                continue;
            };
            let by = by.or_else(|| given.get(&place).copied());
            if let (Some(by), true) = (by, one.depth + after <= least) {
                self.met[one.claim].is = Some(Is::Falls { after, by });
            }
        }
        self.met[claim].is.unwrap_or(Is::Free)
    }

    /// For a claim that falls, the other claim of the edge that gives it.
    fn behind(&mut self, claim: usize) -> Option<usize> {
        match self.is(claim) {
            Is::Falls {
                by: (_, (a, b)), ..
            } => Some(if a == claim { b } else { a }),
            Is::Known | Is::Free => None,
        }
    }

    /// A claim that is certain comes with what it follows from.
    fn cite(&mut self, mut claim: usize) {
        while !self.met[claim].cited {
            if self.met[claim].own.is_none() {
                self.inside.push(claim);
            }
            self.met[claim].cited = true;
            match self.behind(claim) {
                Some(other) => claim = other,
                None => return,
            }
        }
    }

    fn take(&mut self, claim: usize, going: Going) {
        if self.met[claim].own.is_some_and(|read| read >= going) {
            return;
        }
        if self.is(claim) != Is::Free {
            self.cite(claim);
        } else if self.met[claim].own.is_none() {
            self.inside.push(claim);
        }
        self.met[claim].own = Some(going);
        self.next.push((claim, going));
    }

    /// What these names reach. Around a claim that is not certain, every edge is followed
    /// and every claim taken; a claim that is certain ends that, and is cited. One the
    /// call only mentions is cited as well; one it asks about is read with what names it
    /// and what could give it ([`Going`]).
    fn reach(&mut self, names: &BTreeSet<String>, asked: &BTreeSet<String>) {
        loop {
            for name in names {
                let claim = self.named(name.clone(), None);
                if self.met[claim].nodes.is_empty() {
                    continue;
                }
                if self.is(claim) == Is::Free || asked.contains(name) {
                    self.take(claim, Going::Asked);
                } else {
                    self.cite(claim);
                }
            }
            while let Some((claim, going)) = self.next.pop() {
                match self.is(claim) {
                    Is::Free => self.around(claim),
                    // Taken again since, to be read with more.
                    _ if self.met[claim].own != Some(going) => {}
                    is => self.around_certain(claim, is, going),
                }
            }
            // A node its name had not found came late: what was read is kept, and gone
            // through again.
            if !self.grown {
                return;
            }
            self.grown = false;
            for claim in &mut self.met {
                (claim.is, claim.own, claim.cited) = (None, None, false);
            }
            self.inside.clear();
            self.lines.clear();
            self.between.clear();
        }
    }

    /// Follow the edges of a claim that is not certain: all of them are read, one between
    /// two such claims from the one it leaves.
    fn around(&mut self, claim: usize) {
        for nth in 0..self.met[claim].nodes.len() {
            let node = self.met[claim].nodes[nth].node;
            for (side, back) in [(Side::From, false), (Side::To, true)] {
                for at in 0..self.ends(claim, nth, side) {
                    let (other, link) = self.end(claim, nth, side, at);
                    let Some(there) = self.claim(other) else {
                        continue;
                    };
                    let free = self.is(there) == Is::Free;
                    match free {
                        true => self.take(there, Going::Asked),
                        false => self.cite(there),
                    }
                    if !(free && back) {
                        let line = line((node, claim), link, (other, there), back);
                        self.lines.push(line);
                    }
                }
            }
        }
    }

    /// Follow the edges of a claim that is certain.
    fn around_certain(&mut self, claim: usize, is: Is<G::Node>, going: Going) {
        let falls = is != Is::Known;
        for nth in 0..self.met[claim].nodes.len() {
            let node = self.met[claim].nodes[nth].node;
            for (side, back) in [(Side::From, false), (Side::To, true)] {
                // The edges to read here, each as often as the graph has it.
                let mut read: BTreeMap<Line<G::Node>, usize> = BTreeMap::new();
                for at in 0..self.ends(claim, nth, side) {
                    let (other, link) = self.end(claim, nth, side, at);
                    // Whether the edge could tie two claims that are certain: a reason, a
                    // need of something known that falls, two known that exclude each other.
                    // Of a claim read only as tied to another, nothing else is looked at.
                    let ties = match link {
                        Link::Supports(_) => true,
                        Link::Requires => falls == back,
                        Link::Excludes => !falls,
                    };
                    if going == Going::Tied && !ties {
                        continue;
                    }
                    let Some(there) = self.claim(other) else {
                        continue;
                    };
                    // What cannot hold without a claim that falls is known, or falls as
                    // well: that is all there is to know of it here, however many they are.
                    let known = self.met[there].known;
                    if falls && back && link == Link::Requires && !known {
                        continue;
                    }
                    if going == Going::Tied && link == Link::Excludes && !known {
                        continue;
                    }
                    let other_is = self.is(there);
                    if other_is == Is::Free {
                        if going >= Going::Named {
                            self.take(there, Going::Asked);
                        }
                        continue;
                    }
                    // Between two claims that are certain, a rule that holds as they are
                    // says nothing more.
                    let (first, second) = if back { (other_is, is) } else { (is, other_is) };
                    let goes_without_saying = match link {
                        Link::Requires => first != Is::Known || second == Is::Known,
                        Link::Excludes => first != Is::Known || second != Is::Known,
                        Link::Supports(_) => false,
                    };
                    if !goes_without_saying {
                        self.take(there, Going::Tied);
                    } else if going < Going::Asked {
                        continue;
                    } else {
                        if !falls && there != claim && self.behind(there) == Some(claim) {
                            self.take(there, Going::Named);
                        }
                        if !gives(falls, link, back) {
                            continue;
                        }
                        self.cite(there);
                    }
                    let line = line((node, claim), link, (other, there), back);
                    *read.entry(line).or_default() += 1;
                }
                // Met from its other end as well, an edge is read once.
                self.between.append(&mut read);
            }
        }
    }

    /// Whether a node stands for a claim, told without reading what else bears its name.
    fn stands(&mut self, node: G::Node) -> bool {
        if let Some(read) = self.read.get(&node) {
            return read.is_some();
        }
        let graph = self.graph;
        let stands = self.outside.entry(node);
        *stands.or_insert_with(|| graph.claim(node).is_some())
    }

    /// Whether something in the graph that is not read could give a claim that is certain,
    /// as it is: what rests on a claim held as known, or is a reason for it; what one that
    /// falls cannot hold without, is a reason for, or excludes.
    fn given_beyond(&mut self, claim: usize) -> bool {
        let falls = !self.met[claim].known;
        let count = self.met[claim].nodes.len();
        if !falls && self.met[claim].own.is_none() {
            // Only cited, its edges were not read: they are when they are few.
            let Met { nodes, .. } = &self.met[claim];
            let reach: Option<usize> = nodes.iter().map(|n| self.graph.in_degree(n.node)).sum();
            let assumed = |holder: &Holder<G::Node>| holder.standing != Standing::Known;
            if reach.is_none_or(|reach| reach > FEW) || nodes.iter().any(assumed) {
                return true;
            }
            if reach == Some(0) {
                return false;
            }
        }
        // Those that could give it from another claim that is certain: read, or not, as often
        // as the graph has them.
        let mut lines: Vec<Line<G::Node>> = vec![];
        for nth in 0..count {
            let node = self.met[claim].nodes[nth].node;
            let sides: &[(Side, bool)] = match falls {
                true => &[(Side::From, false), (Side::Excluding, true)],
                false => &[(Side::To, true)],
            };
            for &(side, back) in sides {
                for at in 0..self.ends(claim, nth, side) {
                    let (other, link) = self.end(claim, nth, side, at);
                    if !gives(falls, link, back) || !self.stands(other) {
                        continue;
                    }
                    let Some(&Some(there)) = self.read.get(&other) else {
                        return true;
                    };
                    let Met { own, cited, .. } = self.met[there];
                    match (own, cited) {
                        // All the edges of a claim taken that is not certain are read.
                        (Some(_), false) => {}
                        (None, false) => return true,
                        // An edge between two nodes of one claim is met from each.
                        _ if there == claim && back && link == Link::Excludes => {}
                        _ => lines.push(line((node, claim), link, (other, there), back)),
                    }
                }
            }
        }
        lines.sort_unstable();
        lines
            .chunk_by(|a, b| a == b)
            .any(|same| self.between.get(&same[0]) != Some(&same.len()))
    }

    /// What was read, as a theory, and how many nodes say something there: what each claim
    /// taken says, and that those only cited are known, then the edges, in the order of
    /// [`theory_of`]. A claim that falls and is only cited is declared, and nothing said of
    /// it but what gives it.
    fn theory(mut self) -> Result<(Theory, usize), String> {
        // What gives each claim that falls, unless it is read already.
        for at in 0..self.inside.len() {
            if let Is::Falls { by, .. } = self.is(self.inside[at]) {
                self.between.entry(by).or_insert(1);
            }
        }
        let mut beyond: Vec<usize> = vec![];
        for at in 0..self.inside.len() {
            let claim = self.inside[at];
            if self.is(claim) != Is::Free && self.given_beyond(claim) {
                beyond.push(claim);
            }
        }
        let mut theory = Theory::new();
        let mut nodes: Vec<(G::Node, usize, Standing)> = vec![];
        for &claim in &self.inside {
            let holders = self.met[claim].nodes.iter();
            nodes.extend(holders.map(|holder| (holder.node, claim, holder.standing)));
        }
        // A claim is declared at its first node, as on the whole graph.
        nodes.sort_unstable_by_key(|&(node, claim, _)| (node, claim));
        let mut claims: Vec<Option<Lit>> = vec![None; self.met.len()];
        let mut said = 0;
        for (_, claim, standing) in nodes {
            let lit = match claims[claim] {
                Some(lit) => lit,
                None => *claims[claim].insert(theory.claim(&self.met[claim].name)?),
            };
            match standing {
                Standing::Known => theory.known(lit)?,
                Standing::Assumed(trust) if self.met[claim].own.is_some() => {
                    theory.assume(lit, trust)?
                }
                // Cited only: that the claim is also assumed is said in its own part.
                Standing::Assumed(_) => continue,
            };
            said += 1;
        }
        let mut lines = std::mem::take(&mut self.lines);
        for (&line, &times) in &self.between {
            lines.extend(std::iter::repeat_n(line, times));
        }
        lines.sort_unstable();
        for ((_, _, link), (from, to)) in lines {
            if let (Some(from), Some(to)) = (claims[from], claims[to]) {
                link.say(&mut theory, from, to)?;
            }
        }
        for claim in beyond {
            if let Some(claim) = claims[claim] {
                theory.named_elsewhere(claim)?;
            }
        }
        Ok((theory, said))
    }
}

/// An edge seen from the node of a claim: `back` when it reaches it.
fn line<N>(here: (N, usize), link: Link, there: (N, usize), back: bool) -> Line<N> {
    let (from, to) = if back { (there, here) } else { (here, there) };
    ((from.0, to.0, link), (from.1, to.1))
}

/// Whether an edge could give a claim at one of its ends as it is: `falls` when the claim
/// is certain not to hold, `back` when the edge reaches it. What needs a claim, or is a
/// reason for it, could give that it holds; that it does not could come from what it
/// needs, what it is a reason for, and what does not go with it.
fn gives(falls: bool, link: Link, back: bool) -> bool {
    match (falls, link) {
        (false, link) => back && link != Link::Excludes,
        (true, Link::Excludes) => true,
        (true, _) => !back,
    }
}

/// The nodes these names reach, every name taken as asked about ([`theory_for`]): the nodes
/// so named, then every node an edge links to one already found, either way, and every node
/// that bears the name of one already found, a claim that is certain ending the chain. With
/// them, the nodes that hold as known a claim they cite, and those of the claims it
/// excludes, one after the other, down to the ones they cite.
pub fn reached<G: Graph>(graph: &G, names: &BTreeSet<String>) -> BTreeSet<G::Node> {
    let mut reading = Reading::new(graph);
    reading.reach(names, names);
    let inside = reading.inside.iter().map(|&claim| &reading.met[claim]);
    let nodes = inside.flat_map(|claim| {
        // Of a claim that is only cited and held as known, what holds it so.
        let whole = claim.own.is_some() || !claim.known;
        let kept = move |holder: &&Holder<_>| whole || holder.standing == Standing::Known;
        claim.nodes.iter().filter(kept).map(|holder| holder.node)
    });
    nodes.collect()
}

/// The theory of the part of the graph these names reach, and how many of its nodes say
/// something there: the statements and rules of [`theory_of`] over the whole graph that are
/// of that part, in the same order, with what holds as known the claims they cite. Every
/// name is taken as asked about ([`theory_for`]).
pub fn theory_around<G: Graph>(
    graph: &G,
    names: &BTreeSet<String>,
) -> Result<(Theory, usize), String> {
    theory_for(graph, names, names)
}

/// [`theory_around`] for a call: `names` are the claims it mentions ([`mentioned`]),
/// `asked` those it asks about ([`asked`]). A claim that is certain and that the call only
/// mentions is read alone, with what it follows from; one it asks about, with what names it
/// and what could give it. It is what a tool bound to the whole graph's theory reads for
/// that call when it cuts it as a graph is (`ResolveTool::cut_as_read_by_edges`).
pub fn theory_for<G: Graph>(
    graph: &G,
    names: &BTreeSet<String>,
    asked: &BTreeSet<String>,
) -> Result<(Theory, usize), String> {
    let mut reading = Reading::new(graph);
    reading.reach(names, asked);
    reading.theory()
}
