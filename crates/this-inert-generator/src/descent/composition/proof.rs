use super::*;
use crate::resolve::{
    self, Level, Lit, Query, Rule, Status, Theory, Verdict,
    graph::{self, Graph, Link},
};
use std::collections::BTreeSet;

// Only facts live in this graph. The edges to choices (which are not
// assertions) belong to the theory. Empirical weights never enter it.
struct Facts<'a>(&'a [Observation]);

impl Graph for Facts<'_> {
    type Node = usize;

    fn named(&self, name: &str) -> Vec<usize> {
        (0..self.0.len())
            .filter(|&i| self.claim(i).is_some_and(|(key, _)| key == name))
            .collect()
    }

    fn claim(&self, i: usize) -> Option<(String, Standing)> {
        let o = self.0.get(i)?;
        (o.standing == Standing::Known).then(|| (format!("obs{i}r{}", o.revision), o.standing))
    }

    fn links_from(&self, _: usize) -> Vec<(usize, Link)> {
        vec![]
    }

    fn links_to(&self, _: usize) -> Vec<(usize, Link)> {
        vec![]
    }
}

// Use ordinal labels: host names and semantic values may contain '=', '!' or
// whitespace. The enclosing report retains the exact mapping and revisions.
fn domain(t: &mut Theory, name: &str, size: usize) -> Result<Vec<Lit>, String> {
    let labels: Vec<_> = (0..size).map(|i| i.to_string()).collect();
    t.choice(name, &labels)?;
    labels.iter().map(|label| t.pick(name, label)).collect()
}

fn encode(p: &Problem) -> Result<(Theory, Query, Vec<String>), String> {
    let facts = Facts(&p.observations);
    let mut t = graph::theory_of(&facts, 0..p.observations.len())?;
    let mut picks = Vec::new();
    for (i, part) in p.parts.iter().enumerate() {
        picks.push(domain(&mut t, &format!("part{i}"), part.options.len())?);
    }
    for tuple in &p.forbidden {
        t.rule(Rule::never(tuple.iter().map(|&(i, j)| picks[i][j])))?;
    }
    for (k, obs) in p.observations.iter().enumerate() {
        if let Some((name, _)) = facts.claim(k) {
            let fact = t.claim(&name)?;
            for &(i, j) in &obs.rejects {
                t.excludes(fact, picks[i][j])?;
            }
        }
    }

    // Exactly one target pick implies exactly one projected value. Multiple
    // picks can give the same answer without settling which pick to use.
    let options = &p.parts[p.target].options;
    let values: Vec<_> = options
        .iter()
        .map(|v| v.value.clone())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    let why = domain(&mut t, "answer", values.len())?;
    for (pick, option) in picks[p.target].iter().zip(options) {
        let index = values.binary_search(&option.value).expect("declared above");
        t.implies(*pick, why[index])?;
    }
    Ok((
        t,
        Query {
            why,
            consequences: false,
            ..Query::default()
        },
        values,
    ))
}

pub(super) fn theory(p: &Problem) -> Result<Theory, String> {
    Ok(encode(p)?.0)
}

fn next_probe(probes: &[Probe], values: &[String]) -> Option<String> {
    probes
        .iter()
        .filter_map(|probe| {
            let mut bins = BTreeMap::new();
            for value in values {
                *bins.entry(&probe.outcomes[value]).or_insert(0usize) += 1;
            }
            let worst = *bins.values().max()?;
            let collisions = bins.values().map(|n| n * n).sum::<usize>();
            (worst < values.len()).then_some((worst, collisions, probe.cost, &probe.id))
        })
        .min()
        .map(|(_, _, _, id)| id.clone())
}

fn conclude(p: &Problem, answer: &Answer, domain: Vec<String>) -> Conclusion {
    if answer.status() == Status::Contradiction
        && answer.conflict().is_some_and(|c| c.proof.is_some())
    {
        return Conclusion::Impossible;
    }
    if answer.status() != Status::Consistent
        || !answer.known_holds()
        || answer.reasons().len() != domain.len()
    {
        return Conclusion::Unknown;
    }
    let mut values = Vec::new();
    let mut complete = true;
    for (value, reason) in domain.into_iter().zip(answer.reasons()) {
        let proved = reason.proof.is_some() && reason.level == Some(Level::Certain);
        match reason.verdict {
            Verdict::Follows if proved => return Conclusion::Certain(value),
            Verdict::RuledOut if proved => {}
            // Native Open means two checked scenarios, one on each side.
            Verdict::Open => values.push(value),
            _ => complete = false,
        }
    }
    if !complete || values.len() < 2 {
        return Conclusion::Unknown;
    }
    Conclusion::Ambiguous {
        next: next_probe(&p.probes, &values),
        values,
    }
}

pub(super) fn prove(
    p: &Problem,
    steps: u64,
    checks: u64,
    work: &mut Work,
) -> Result<(Conclusion, Answer), String> {
    let (t, query, values) = encode(p)?;
    let mut limits = resolve::Limits::DEFAULT;
    limits.search.steps = steps;
    limits.checks = checks;
    let (answer, proof_steps, checks_used, decisions) = t.resolve_metered(&query, limits);
    work.proof_steps = proof_steps;
    work.proof_decisions = decisions;
    work.checks = checks_used;
    Ok((conclude(p, &answer, values), answer))
}

#[test]
fn probes_rank_residual_before_collisions_cost_and_identity() {
    let values: Vec<_> = (0..10).map(|i| i.to_string()).collect();
    let probe = |id: &str, cost, labels: &str| Probe {
        id: id.into(),
        cost,
        outcomes: values
            .iter()
            .cloned()
            .zip(labels.chars().map(|c| c.to_string()))
            .collect(),
    };
    let probes = [
        probe("constant", 0, "0000000000"),
        probe("low_collision", 0, "0000123456"),
        probe("low_cost", 0, "0001112223"),
        probe("a", 9, "0001112233"),
        probe("z", 8, "0001112233"),
        probe("b", 8, "0001112233"),
    ];
    assert_eq!(next_probe(&probes[..1], &values), None);
    assert_eq!(next_probe(&probes, &values).as_deref(), Some("b"));
}

#[test]
fn refutation_without_replay_credit_does_not_certify_impossibility() {
    // All four binary pairs are excluded. Unit propagation alone cannot
    // detect this conflict, so replay must include the search's lemmas.
    let mut p = Problem {
        id: "pairs".into(),
        revision: 1,
        ..Problem::default()
    };
    for i in 0..2 {
        p.parts.push(Part {
            id: format!("p{i}"),
            revision: 1,
            scale: 0,
            kind: "bit".into(),
            inputs: BTreeMap::new(),
            options: (0..2)
                .map(|j| Variant {
                    tool: format!("bit{i}_{j}"),
                    value: j.to_string(),
                    cost: 0,
                })
                .collect(),
        });
        for j in 0..2 {
            p.forbidden.push(vec![(0, i), (1, j)]);
        }
    }
    for (steps, checks, expected) in [
        (0, 100_000, Conclusion::Unknown),
        (100_000, 0, Conclusion::Unknown),
        (100_000, 100_000, Conclusion::Impossible),
    ] {
        let mut work = Work::default();
        let (actual, answer) = prove(&p, steps, checks, &mut work).unwrap();
        assert_eq!(actual, expected);
        assert!(answer.matches_theory(&theory(&p).unwrap()));
        assert!(work.proof_steps <= steps && work.checks <= checks);
    }
}
