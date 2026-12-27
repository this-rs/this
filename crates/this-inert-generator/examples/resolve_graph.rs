//! A graph of claims a host already holds, answered without a model and without a request:
//! nodes become claims, edges become rules, and what was observed is all that is known.
//!
//! The graph is written here as plain rows, the way a host reads them out of its store: a
//! node with a label and a standing, an edge with a type. Which edge means what is the
//! host's choice, made once, in [`theory_of`].
//!
//! ```text
//! cargo run -q -p this-inert-generator --example resolve_graph
//! ```
use this_inert_generator::resolve::{Limits, Lit, Query, Rule, Theory};

/// How much a node is worth as a premise.
enum Standing {
    /// Measured, and the measure can be run again: known.
    Observed,
    /// Somebody said so: held until it conflicts, at this trust.
    Asserted(u32),
    /// Nothing says it holds: open.
    Open,
}

struct Node {
    name: &'static str,
    standing: Standing,
}

enum Edge {
    /// The first cannot hold without the second.
    DependsOn(&'static str, &'static str),
    /// The two cannot both hold.
    Refutes(&'static str, &'static str),
    /// Evidence for a claim: the premises together give it. An inference someone drew, so
    /// it can itself be what is wrong: it carries a trust.
    Supports(&'static [&'static str], &'static str, u32),
}

fn theory_of(nodes: &[Node], edges: &[Edge]) -> Result<Theory, String> {
    let mut t = Theory::new();
    for node in nodes {
        let claim = t.claim(node.name)?;
        match node.standing {
            Standing::Observed => t.known(claim).map(drop)?,
            Standing::Asserted(trust) => t.assume(claim, trust).map(drop)?,
            Standing::Open => {}
        }
    }
    for edge in edges {
        match edge {
            Edge::DependsOn(a, b) => {
                let (a, b) = (t.claim(a)?, t.claim(b)?);
                t.rule(
                    Rule::when([a])
                        .then([b])
                        .named(format!("{} needs it", t.name(a))),
                )?;
            }
            Edge::Refutes(a, b) => {
                let (a, b) = (t.claim(a)?, t.claim(b)?);
                t.excludes(a, b)?;
            }
            Edge::Supports(premises, claim, trust) => {
                let premises: Vec<Lit> = premises
                    .iter()
                    .map(|p| t.claim(p))
                    .collect::<Result<_, _>>()?;
                let claim = t.claim(claim)?;
                let name = format!("evidence for {}", t.name(claim));
                t.rule(
                    Rule::when(premises)
                        .then([claim])
                        .named(name)
                        .trusted(*trust),
                )?;
            }
        }
    }
    Ok(t)
}

fn main() -> Result<(), String> {
    let nodes = [
        Node {
            name: "divergence_measured",
            standing: Standing::Observed,
        },
        Node {
            name: "same_threads",
            standing: Standing::Observed,
        },
        Node {
            name: "codec_exact",
            standing: Standing::Asserted(3),
        },
        Node {
            name: "cache_reusable",
            standing: Standing::Asserted(2),
        },
        Node {
            name: "codec_lossy",
            standing: Standing::Open,
        },
        Node {
            name: "certificate_valid",
            standing: Standing::Open,
        },
    ];
    let edges = [
        Edge::DependsOn("cache_reusable", "codec_exact"),
        Edge::DependsOn("certificate_valid", "codec_exact"),
        Edge::Refutes("codec_exact", "codec_lossy"),
        Edge::Supports(&["divergence_measured", "same_threads"], "codec_lossy", 8),
    ];
    let theory = theory_of(&nodes, &edges)?;
    let certificate = theory.clone().claim("certificate_valid")?;
    let query = Query {
        why: vec![certificate],
        repairs: 5,
        ..Query::default()
    };
    let answer = theory.resolve(&query, Limits::DEFAULT);
    println!("{}", answer.text(&theory));
    Ok(())
}
