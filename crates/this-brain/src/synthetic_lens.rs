//! Local, synthetic measurement witness. No physical law or audio renderer is qualified here.
//! Obrain weights influence only ties between independently eligible, proved candidates.
use obrain_cognitive::persona::CognitivePersona;
use obrain_common::types::NodeId;
use std::collections::BTreeSet;
use this_inert_generator::descent::{self, Below, Descended, Limits, Question, Refusal, Scales};

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub enum Domain {
    SceneAcoustics,
    VocalSource,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Unit {
    SyntheticRaw,
    SyntheticIntermediate,
    SyntheticResponse,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Kind {
    pub domain: Domain,
    pub unit: Unit,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Affine {
    pub from: Kind,
    pub to: Kind,
    pub gain: i32,
    pub bias: i32,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub struct Version {
    pub node: u64,
    pub revision: u32,
}
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Lens {
    id: Version,
    stages: Vec<Affine>,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Error {
    Incompatible,
    Bounds,
    Samples,
    Overlap,
    NoCandidate,
    Unproved,
    Duplicate,
    InvalidFeedback,
    Solver(Refusal),
}
impl Lens {
    pub fn declare(id: Version, stages: Vec<Affine>) -> Result<Self, Error> {
        if id.revision == 0 || stages.is_empty() || stages.len() > 16 {
            return Err(Error::Bounds);
        }
        if stages.iter().any(|a| {
            a.from.domain != a.to.domain
                || a.gain.unsigned_abs() > 16
                || a.bias.unsigned_abs() > 1024
        }) || stages.windows(2).any(|s| s[0].to != s[1].from)
        {
            return Err(Error::Incompatible);
        }
        Ok(Self { id, stages })
    }
    pub fn id(&self) -> Version {
        self.id
    }
    pub fn from(&self) -> Kind {
        self.stages[0].from
    }
    pub fn to(&self) -> Kind {
        self.stages.last().unwrap().to
    }
    pub fn cost(&self) -> u32 {
        self.stages.len() as u32
    }
    pub fn apply(&self, x: i32) -> Result<i32, Error> {
        self.stages.iter().try_fold(x, |n, s| {
            n.checked_mul(s.gain)
                .and_then(|v| v.checked_add(s.bias))
                .ok_or(Error::Bounds)
        })
    }
    /// Composition produces a new version, not inherited validation.
    pub fn compose(id: Version, a: &Self, b: &Self) -> Result<Self, Error> {
        if id.node == a.id.node || id.node == b.id.node || a.to() != b.from() {
            return Err(Error::Incompatible);
        }
        Self::declare(id, a.stages.iter().chain(&b.stages).copied().collect())
    }
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Sample {
    pub id: u64,
    pub x: i32,
    pub y: i32,
}
#[derive(Clone, Debug)]
pub struct Dataset {
    pub from: Kind,
    pub to: Kind,
    pub train: Vec<Sample>,
    pub holdout: Vec<Sample>,
}
impl Dataset {
    fn check(&self) -> Result<(), Error> {
        if self.train.len() < 2
            || self.holdout.len() < 2
            || self.train.len() + self.holdout.len() > 4096
        {
            return Err(Error::Samples);
        }
        let mut ids = BTreeSet::new();
        let mut xs = BTreeSet::new();
        for s in &self.train {
            if !ids.insert(s.id) || !xs.insert(s.x) {
                return Err(Error::Overlap);
            }
        }
        let train_xs = xs;
        let mut holdout_xs = BTreeSet::new();
        for s in &self.holdout {
            if !ids.insert(s.id) || train_xs.contains(&s.x) || !holdout_xs.insert(s.x) {
                return Err(Error::Overlap);
            }
        }
        Ok(())
    }
    /// Fit only bounded, integral affine calibration to training measurements; no holdout optimization.
    pub fn fit(&self, id: Version) -> Result<Lens, Error> {
        self.check()?;
        let a = self.train[0];
        let b = self.train[1];
        let dx = i64::from(b.x) - i64::from(a.x);
        let dy = i64::from(b.y) - i64::from(a.y);
        if dx == 0 || dy % dx != 0 {
            return Err(Error::Samples);
        }
        let gain = i32::try_from(dy / dx).map_err(|_| Error::Bounds)?;
        let bias = i32::try_from(i64::from(a.y) - i64::from(gain) * i64::from(a.x))
            .map_err(|_| Error::Bounds)?;
        let p = Lens::declare(
            id,
            vec![Affine {
                from: self.from,
                to: self.to,
                gain,
                bias,
            }],
        )?;
        if self.train.iter().any(|s| p.apply(s.x) != Ok(s.y)) {
            return Err(Error::Samples);
        }
        Ok(p)
    }
}
#[derive(Clone, Debug)]
pub struct Evidence {
    lens: Lens,
    train_max: u32,
    holdout_max: u32,
    tested_ids: Vec<u64>,
    tested_xs: Vec<i32>,
}
impl Evidence {
    pub fn measure(lens: &Lens, data: &Dataset) -> Result<Self, Error> {
        data.check()?;
        if data.from != lens.from() || data.to != lens.to() {
            return Err(Error::Incompatible);
        }
        let err = |samples: &[Sample]| {
            samples.iter().try_fold(0u32, |m, s| {
                Ok::<u32, Error>(m.max(lens.apply(s.x)?.abs_diff(s.y)))
            })
        };
        Ok(Self {
            lens: lens.clone(),
            train_max: err(&data.train)?,
            holdout_max: err(&data.holdout)?,
            tested_ids: data
                .train
                .iter()
                .chain(&data.holdout)
                .map(|s| s.id)
                .collect(),
            tested_xs: data
                .train
                .iter()
                .chain(&data.holdout)
                .map(|s| s.x)
                .collect(),
        })
    }
    pub fn errors(&self) -> (u32, u32) {
        (self.train_max, self.holdout_max)
    }
    pub fn lens(&self) -> &Lens {
        &self.lens
    }
}
#[derive(Clone, Copy)]
pub struct Policy {
    pub from: Kind,
    pub to: Kind,
    pub max_error: u32,
    pub max_cost: u32,
}
impl Policy {
    fn accepts(self, e: &Evidence) -> bool {
        e.lens.from() == self.from
            && e.lens.to() == self.to
            && e.lens.cost() <= self.max_cost
            && e.train_max <= self.max_error
            && e.holdout_max <= self.max_error
    }
}
struct Candidates {
    q: Question,
    chosen: Option<usize>,
}
impl Scales for Candidates {
    type Part = ();
    fn question(&mut self, _: &()) -> Question {
        self.q.clone()
    }
    fn settle(&mut self, _: &(), taken: &[u32]) -> Vec<Below<()>> {
        self.chosen = if taken.len() == 1 {
            Some(taken[0] as usize)
        } else {
            None
        };
        vec![]
    }
    fn unsettle(&mut self, _: &(), _: &[u32]) {
        self.chosen = None
    }
}
#[derive(Debug)]
pub struct Selection {
    pub id: Version,
    pub utility: i64,
    pub proof: Descended,
}
/// Compare only admitted evidence. Max holdout error primary, cost secondary,
/// familiarity third. Cost is a count of declarative transforms, not CPU measurements.
pub fn select(
    persona: &CognitivePersona,
    evidence: &[Evidence],
    policy: Policy,
    mut limits: Limits,
) -> Result<Selection, Error> {
    if evidence.len() > 64 {
        return Err(Error::Bounds);
    }
    let mut seen = BTreeSet::new();
    for e in evidence {
        if !seen.insert(e.lens.id.node) {
            return Err(Error::Duplicate);
        }
    }
    let allowed: Vec<_> = evidence.iter().filter(|e| policy.accepts(e)).collect();
    if allowed.is_empty() {
        return Err(Error::NoCandidate);
    }
    let ids: Vec<u32> = (0..allowed.len() as u32).collect();
    let mut apart = vec![];
    for i in 0..ids.len() {
        for j in i + 1..ids.len() {
            apart.push([ids[i], ids[j]])
        }
    }
    let worth: Vec<i64> = allowed
        .iter()
        .map(|e| {
            let high = 100i64 - i64::from(e.lens.cost());
            let familiarity = (persona.knows_weight(NodeId(e.lens.id.node)).clamp(0.0, 1.0) * 100.0)
                .round() as i64;
            (i64::from(policy.max_error) - i64::from(e.holdout_max)) * 100_000
                + high * 101
                + familiarity
                + 1
        })
        .collect();
    // Fixed, modest domain/utility bounds: no overflow in sum of 64 scores.
    if policy.max_error > 1_000_000 {
        return Err(Error::Bounds);
    }
    let mut host = Candidates {
        q: Question {
            worth: worth.clone(),
            apart,
            needs: vec![],
            one_of: vec![ids],
        },
        chosen: None,
    };
    limits.enough = 1;
    let proof = descent::descend(
        &mut host,
        vec![Below {
            part: (),
            left: 1,
            because: vec![],
        }],
        limits,
    )
    .map_err(Error::Solver)?;
    let i = host.chosen.ok_or(Error::Unproved)?;
    if proof.scales.len() != 1
        || proof.scales[0].parts != 1
        || proof.scales[0].proved != 1
        || proof.scales[0].cut != 0
        || proof.scales[0].worth != worth[i]
        || proof.scales[0].most != worth[i]
    {
        return Err(Error::Unproved);
    }
    Ok(Selection {
        id: allowed[i].lens.id,
        utility: worth[i],
        proof,
    })
}
/// Separate executed observation, disjoint from qualification samples. Real Obrain update.
pub fn observed_feedback(
    persona: &mut CognitivePersona,
    e: &Evidence,
    policy: Policy,
    observation: Sample,
    observed_ids: &mut BTreeSet<u64>,
) -> Result<bool, Error> {
    if !policy.accepts(e)
        || e.tested_ids.contains(&observation.id)
        || e.tested_xs.contains(&observation.x)
        || observed_ids.contains(&observation.id)
    {
        return Err(Error::InvalidFeedback);
    }
    let good = e.lens.apply(observation.x)?.abs_diff(observation.y) <= policy.max_error;
    observed_ids.insert(observation.id);
    if good {
        persona.on_reward(&[NodeId(e.lens.id.node)])
    } else {
        persona.on_penalty(&[NodeId(e.lens.id.node)])
    }
    Ok(good)
}
#[cfg(test)]
mod tests {
    use super::*;
    use obrain_cognitive::persona::PersonaId;
    fn kind(d: Domain, u: Unit) -> Kind {
        Kind { domain: d, unit: u }
    }
    const SC: Domain = Domain::SceneAcoustics;
    const VO: Domain = Domain::VocalSource;
    fn raw(d: Domain) -> Kind {
        kind(d, Unit::SyntheticRaw)
    }
    fn mid(d: Domain) -> Kind {
        kind(d, Unit::SyntheticIntermediate)
    }
    fn out(d: Domain) -> Kind {
        kind(d, Unit::SyntheticResponse)
    }
    fn v(node: u64) -> Version {
        Version { node, revision: 1 }
    }
    fn specimen() -> Dataset {
        // independent, fixed oracle table: y = 2*x+3; no call to Lens::apply
        Dataset {
            from: raw(SC),
            to: out(SC),
            train: vec![
                Sample { id: 1, x: 1, y: 5 },
                Sample { id: 2, x: 3, y: 9 },
                Sample { id: 3, x: 7, y: 17 },
            ],
            holdout: vec![
                Sample {
                    id: 4,
                    x: -5,
                    y: -7,
                },
                Sample {
                    id: 5,
                    x: 11,
                    y: 25,
                },
                Sample {
                    id: 6,
                    x: 17,
                    y: 37,
                },
            ],
        }
    }
    fn fixed(id: u64, from: Kind, to: Kind, gain: i32, bias: i32) -> Lens {
        Lens::declare(
            v(id),
            vec![Affine {
                from,
                to,
                gain,
                bias,
            }],
        )
        .unwrap()
    }
    fn direct(id: u64) -> Lens {
        fixed(id, raw(SC), out(SC), 2, 3)
    }
    fn policy() -> Policy {
        Policy {
            from: raw(SC),
            to: out(SC),
            max_error: 0,
            max_cost: 2,
        }
    }
    fn persona() -> CognitivePersona {
        CognitivePersona::new(PersonaId(7), "synthetic persona", "fixture")
    }
    #[test]
    fn train_and_holdout_independent() {
        let d = specimen();
        let l = d.fit(v(1)).unwrap();
        assert_eq!(l, direct(1));
        assert_eq!(Evidence::measure(&l, &d).unwrap().errors(), (0, 0));
        let mut changed = d.clone();
        changed.holdout[0].y = 100;
        assert_eq!(l, changed.fit(v(1)).unwrap());
        assert_eq!(Evidence::measure(&l, &changed).unwrap().errors(), (0, 107));
        let mut leak = d.clone();
        leak.holdout[0].id = 1;
        assert_eq!(leak.fit(v(1)), Err(Error::Overlap));
        leak = d;
        leak.holdout[0].x = 1;
        assert_eq!(leak.fit(v(1)), Err(Error::Overlap));
    }
    #[test]
    fn composition_is_proposal_not_inherited() {
        let a = fixed(1, raw(SC), mid(SC), 2, 0);
        let b = fixed(2, mid(SC), out(SC), 1, 3);
        assert_eq!(Lens::compose(v(4), &b, &a), Err(Error::Incompatible));
        let c = Lens::compose(v(3), &a, &b).unwrap();
        assert_eq!(
            select(&persona(), &[], policy(), Limits::default()).unwrap_err(),
            Error::NoCandidate
        );
        let e = Evidence::measure(&c, &specimen()).unwrap();
        assert!(policy().accepts(&e));
        let wrong = fixed(4, mid(SC), out(SC), 1, 4);
        let wrong_chain = Lens::compose(v(5), &a, &wrong).unwrap();
        let ew = Evidence::measure(&wrong_chain, &specimen()).unwrap();
        assert!(!policy().accepts(&ew));
        let mut p = persona();
        p.add_knows(NodeId(5), 1.0);
        let r = select(&p, &[ew, e], policy(), Limits::default()).unwrap();
        assert_eq!(r.id, v(3));
    }
    #[test]
    fn domain_budget_and_quality_precede_recall() {
        let a = fixed(1, raw(SC), mid(SC), 2, 0);
        let b = fixed(2, mid(SC), out(SC), 1, 3);
        let costly = Evidence::measure(&Lens::compose(v(3), &a, &b).unwrap(), &specimen()).unwrap();
        let mut vocal = specimen();
        vocal.from = raw(VO);
        vocal.to = out(VO);
        let e = Evidence::measure(&fixed(4, raw(VO), out(VO), 2, 3), &vocal).unwrap();
        let bad = Evidence::measure(&fixed(5, raw(SC), out(SC), 3, 3), &specimen()).unwrap();
        let direct = Evidence::measure(&direct(6), &specimen()).unwrap();
        let mut p = persona();
        for n in [3, 4, 5] {
            p.add_knows(NodeId(n), 1.0)
        }
        let mut po = policy();
        po.max_cost = 1;
        let r = select(&p, &[costly, e, bad, direct], po, Limits::default()).unwrap();
        assert_eq!(r.id, v(6));
        assert_eq!(r.proof.scales[0].proved, 1);
    }
    #[test]
    fn actual_obrain_bias_only_after_distinct_observations() {
        let e1 = Evidence::measure(&direct(1), &specimen()).unwrap();
        let e2 = Evidence::measure(&direct(2), &specimen()).unwrap();
        let mut p = persona();
        let mut seen = BTreeSet::new();
        assert_eq!(
            p.biased_sources(&[NodeId(1), NodeId(2)]),
            vec![(NodeId(1), 1.0), (NodeId(2), 1.0)]
        );
        assert_eq!(
            observed_feedback(
                &mut p,
                &e2,
                policy(),
                Sample {
                    id: 1,
                    x: 55,
                    y: 113
                },
                &mut seen
            ),
            Err(Error::InvalidFeedback)
        );
        assert_eq!(p.knows_weight(NodeId(2)), 0.0);
        assert!(
            observed_feedback(
                &mut p,
                &e2,
                policy(),
                Sample {
                    id: 7,
                    x: 23,
                    y: 49
                },
                &mut seen
            )
            .unwrap()
        );
        assert_eq!(p.knows_weight(NodeId(2)), 0.2);
        assert_eq!(p.biased_sources(&[NodeId(2)])[0].1, 1.1);
        let selection = select(&p, &[e1.clone(), e2.clone()], policy(), Limits::default()).unwrap();
        assert_eq!(selection.id, v(2));
        assert!(
            !observed_feedback(
                &mut p,
                &e2,
                policy(),
                Sample {
                    id: 8,
                    x: 29,
                    y: 77
                },
                &mut seen
            )
            .unwrap()
        );
        assert!((p.knows_weight(NodeId(2)) - 0.15).abs() < 1e-12);
        assert_eq!(
            observed_feedback(
                &mut p,
                &e2,
                policy(),
                Sample {
                    id: 8,
                    x: 29,
                    y: 61
                },
                &mut seen
            ),
            Err(Error::InvalidFeedback)
        );
    }
    #[test]
    fn bounded_descent_never_claims_unproved() {
        let e = Evidence::measure(&direct(1), &specimen()).unwrap();
        let limits = Limits {
            parts: 0,
            ..Limits::default()
        };
        assert!(select(&persona(), std::slice::from_ref(&e), policy(), limits).is_err());
        let limits = Limits {
            steps: 0,
            ..Limits::default()
        };
        assert!(select(&persona(), &[e], policy(), limits).is_err());
    }
    #[test]
    fn stale_duplicate_revision_not_admitted() {
        let d = specimen();
        let a = Evidence::measure(&direct(9), &d).unwrap();
        let revised = Lens::declare(
            Version {
                node: 9,
                revision: 2,
            },
            vec![Affine {
                from: raw(SC),
                to: out(SC),
                gain: 1,
                bias: 3,
            }],
        )
        .unwrap();
        assert!(!policy().accepts(&Evidence::measure(&revised, &d).unwrap()));
        assert_eq!(
            select(
                &persona(),
                &[a, Evidence::measure(&revised, &d).unwrap()],
                policy(),
                Limits::default()
            )
            .unwrap_err(),
            Error::Duplicate
        );
    }
    #[test]
    fn independent_rank_oracle() {
        // Independently rank admissible fixture error, cost and Obrain prior, lexicographically.
        let d = specimen();
        let mut po = policy();
        po.max_error = 32;
        let es: Vec<_> = (0..7)
            .map(|b| Evidence::measure(&fixed(10 + b as u64, raw(SC), out(SC), 2, b), &d).unwrap())
            .collect();
        let mut p = persona();
        p.add_knows(NodeId(16), 1.0);
        let best = es
            .iter()
            .min_by_key(|e| {
                (
                    e.holdout_max,
                    e.lens.cost(),
                    (100.0 - p.knows_weight(NodeId(e.lens.id.node)) * 100.0).round() as u32,
                )
            })
            .unwrap();
        assert_eq!(best.lens.id, v(13));
        for seed in 0..8 {
            let limits = Limits {
                seed,
                ..Limits::default()
            };
            let r = select(&p, &es, po, limits).unwrap();
            assert_eq!(r.id, best.lens.id);
            assert_eq!(r.proof.scales[0].most, r.proof.scales[0].worth)
        }
    }
}
