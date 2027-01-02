//! Join locally numbered problems by shared, versioned declarations.
use super::*;
use std::collections::BTreeSet;

type Mapping = Vec<Vec<usize>>;

/// The projections of one global receipt into the source fragments.
/// Keeps full reads, even where two sources contributed the same constraint.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Composition {
    sources: Arc<[Problem]>,
    mapping: Mapping,
    report: Report,
}

impl Composition {
    pub fn report(&self) -> &Report {
        &self.report
    }

    pub fn sources(&self) -> &[Problem] {
        &self.sources
    }

    /// The global plan in a fragment's own part order. No local optimality
    /// claim is made. An unknown fragment or an absent plan returns None.
    pub fn selected(&self, fragment: usize) -> Option<Vec<usize>> {
        let picks = &self.report.plan.as_ref()?.selected;
        Some(
            self.mapping
                .get(fragment)?
                .iter()
                .map(|&i| picks[i])
                .collect(),
        )
    }

    /// Check the entire read set, including locally redundant declarations.
    pub fn verify(&self, current: &[Problem], steps: u64) -> bool {
        current == self.sources()
            && join(current).is_ok_and(|(problem, mapping)| {
                self.mapping == mapping && self.report.verify(&problem, steps)
            })
    }
}

impl Session {
    /// Solve the joint constraints of all fragments. The first names the
    /// requested projection and its probes. Other targets are ordinary parts.
    /// Fragment ids must be unique. Part and observation ids are global.
    /// A shared declaration must agree exactly after translating local ranks.
    pub fn compose(
        &mut self,
        fragments: &[Problem],
        steps: u64,
        strategy: Strategy,
    ) -> Result<Composition, String> {
        let (problem, mapping) = join(fragments)?;
        let report = self.solve_with(&problem, steps, strategy)?;
        Ok(Composition {
            sources: Arc::from(fragments),
            mapping,
            report,
        })
    }
}

fn join(fragments: &[Problem]) -> Result<(Problem, Mapping), String> {
    if fragments.is_empty() || fragments.len() > model::MAX_PARTS {
        return Err("invalid fragment count".into());
    }
    let root = &fragments[0];
    let mut ids = BTreeSet::new();
    let mut parts = BTreeMap::new();
    let mut mapping = Vec::with_capacity(fragments.len());
    // Allocate each producer once, before following any port. Local cycles,
    // invalid indices and duplicate ids must not disappear during translation.
    for source in fragments {
        if !ids.insert(&source.id) {
            return Err("duplicate fragment id".into());
        }
        source.validate()?;
        let mut local = Vec::with_capacity(source.parts.len());
        for part in &source.parts {
            let next = parts.len();
            local.push(*parts.entry(&part.id).or_insert(next));
        }
        if parts.len() > model::MAX_PARTS {
            return Err("too many joint parts".into());
        }
        mapping.push(local);
    }
    let mut problem = Problem {
        id: root.id.clone(),
        revision: root.revision,
        target: mapping[0][root.target],
        probes: root.probes.clone(),
        ..Problem::default()
    };
    let mut observations = BTreeMap::new();
    let mut relations = BTreeSet::new();
    let mut size = 0;
    for (source, local) in fragments.iter().zip(&mapping) {
        let translate = |row: &[Pick]| {
            let mut row: Vec<_> = row.iter().map(|&(i, j)| (local[i], j)).collect();
            row.sort_unstable();
            row
        };
        for (part, &i) in source.parts.iter().zip(local) {
            let mut part = part.clone();
            for port in part.inputs.values_mut() {
                port.part = local[port.part];
            }
            if i == problem.parts.len() {
                problem.parts.push(part);
            } else if problem.parts[i] != part {
                return Err(format!("incompatible shared part {}", part.id));
            }
        }
        for row in &source.forbidden {
            if relations.insert(translate(row)) {
                size += row.len();
            }
        }
        for observation in &source.observations {
            let mut obs = observation.clone();
            obs.rejects = translate(&obs.rejects);
            if let Some(&k) = observations.get(&obs.id) {
                if problem.observations[k] != obs {
                    return Err(format!("incompatible shared observation {}", obs.id));
                }
            } else {
                size += obs.rejects.len();
                observations.insert(obs.id.clone(), problem.observations.len());
                problem.observations.push(obs);
            }
        }
        if size > 65536 || relations.len() > 8192 || observations.len() > 2048 {
            return Err("joint relation limit exceeded".into());
        }
    }
    problem.forbidden = relations.into_iter().collect();
    // solve_with validates the combined instance before any work. The
    // verifier matches it against the immutable, already validated snapshot.
    Ok((problem, mapping))
}
