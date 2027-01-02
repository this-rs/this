//! Matched comparisons of earlier, externally audited experiments.
use super::*;

/// A reserved challenge. A cell straddling a threshold has no unanimous
/// prediction. The host authenticates the measurements and controls.
#[derive(Serialize)]
pub struct Challenge {
    pub receipt: String,
    pub observed: Option<String>,
    pub predictions: Vec<Option<String>>,
}

pub struct Comparison {
    pub local: Journal,
    pub transferred: Journal,
    pub challenges: Vec<Challenge>,
}

#[derive(Clone, Default, Debug, Serialize)]
struct History {
    classes: [i32; 2],
    novel: i32,
    wins: usize,
    repeated: usize,
    recovered: usize,
}
impl History {
    fn transfer(&self) -> bool {
        self.wins >= 2
            && self.classes.iter().all(|n| *n >= 0)
            && self.classes.iter().sum::<i32>() > 0
            && self.novel >= 0
    }

    fn defer(&self) -> bool {
        self.repeated >= 2 && self.recovered == 0
    }
}

#[derive(Clone, Serialize)]
pub(super) struct Calibration {
    transfer: bool,
    contract: String,
    counts: BTreeMap<String, History>,
    provenance: String,
}

fn contract(s: &Study) -> String {
    let domains = s
        .factors
        .iter()
        .enumerate()
        .map(|(i, f)| {
            let mut cuts: Vec<_> = s
                .pool
                .iter()
                .filter(|p| p.factor == i)
                .map(|p| (&p.predictions, p.cost))
                .collect();
            cuts.sort();
            (&f.id, (f, cuts))
        })
        .collect::<BTreeMap<_, _>>();
    crate::digest(&(s.revision, s.lambda, s.units, s.steps, s.slice, domains))
}

fn reversed(first: &Study, second: &Study) -> bool {
    first.pool.len() == second.pool.len()
        && first.pool.iter().rev().zip(&second.pool).all(|(a, b)| {
            first.factors[a.factor].id == second.factors[b.factor].id && a.context == b.context
        })
}

fn admissible(s: &Study) -> bool {
    s.grafts.is_empty() && s.pool.iter().all(|p| p.cost == 1) && s.policy == Policy::Adaptive
}

impl Comparison {
    fn score(&self, i: usize) -> (i32, i32, bool, bool) {
        let challenge = &self.challenges[i];
        let exact = |j: &Journal| {
            let Some(answer) = &challenge.observed else {
                return false;
            };
            let live = &j.state[i].live;
            !live.is_empty()
                && live
                    .iter()
                    .all(|&m| challenge.predictions[m].as_ref() == Some(answer))
        };
        let mut repeated = false;
        let mut recovered = false;
        for j in [&self.local, &self.transferred] {
            let mut denied = false;
            for x in j
                .purchases()
                .filter(|p| j.log.study.pool[p.probe].factor == i)
            {
                if denied {
                    repeated |= x.value.is_none();
                    recovered |= x.value.is_some();
                }
                denied |= x.value.is_none();
            }
        }
        let win = |j: &Journal| i32::from(j.qualified(i).is_some());
        (
            win(&self.transferred) - win(&self.local),
            i32::from(exact(&self.transferred)) - i32::from(exact(&self.local)),
            repeated,
            recovered,
        )
    }

    fn validate(&self, c: &TransferCredit<'_>, expected: &str) -> Result<(), String> {
        let left = &self.local;
        let right = &self.transferred;
        let s = &left.log.study;
        let mut other = right.log.study.clone();
        other.objective.clone_from(&s.objective);
        if s != &other
            || !admissible(s)
            || contract(s) != expected
            || self.challenges.len() != s.factors.len()
            || left.log.transfer.is_some()
            || right.log.transfer.as_ref().is_none_or(|m| {
                !c.matches(&m.sources) || m.steps.len() != right.purchases().count()
            })
        {
            return Err("unmatched contracts or sources".into());
        }
        Journal::restore(s.clone(), &left.checkpoint()?)?;
        Journal::restore_with_credit(right.log.study.clone(), &right.checkpoint()?, c)?;
        for j in [left, right] {
            if j.purchases().count() != s.units as usize
                || j.log.events.iter().any(|e| {
                    !matches!(
                        e,
                        Event::Acquire(_)
                            | Event::Refused { .. }
                            | Event::Review { accepted: true, .. }
                    )
                })
            {
                return Err("incomplete or invalidated calibration trial".into());
            }
        }
        Ok(())
    }
}

impl<'a> TransferCredit<'a> {
    /// Learn only from completed, authenticated counterfactual pairs.
    /// Each [direct, reverse] block supplies at most one supporting case.
    pub fn calibrated(
        mut self,
        pairs: &'a [[Comparison; 2]],
        transfer: bool,
    ) -> Result<Self, String> {
        if !self.peers_only || self.calibration.is_some() || !(1..=64).contains(&pairs.len()) {
            return Err("calibration requires a bounded panel and raw peer credit".into());
        }
        let expected = contract(&pairs[0][0].local.log.study);
        let mut counts = BTreeMap::<String, History>::new();
        let mut pins = vec![];
        let mut reserved = BTreeSet::new();
        let mut contexts = BTreeSet::new();
        for block in pairs {
            let mut wins = BTreeSet::new();
            let mut repeats = BTreeSet::new();
            let mut recoveries = BTreeSet::new();
            let mut evidence = BTreeSet::new();
            let mut identity = None;
            let mut seen = BTreeMap::new();
            let mut roles = BTreeMap::new();
            let mut reviews = BTreeMap::new();
            for (order, pair) in block.iter().enumerate() {
                pair.validate(&self, &expected)?;
                let left = &pair.local;
                let right = &pair.transferred;
                let s = &left.log.study;
                let mut bind =
                    |proof: &str, role: &str, factor: usize, context: &str| -> Result<(), String> {
                        let identity = (
                            role.to_owned(),
                            s.factors[factor].id.clone(),
                            context.to_owned(),
                        );
                        if roles
                            .insert(proof.to_owned(), identity.clone())
                            .is_some_and(|old| old != identity)
                        {
                            return Err("calibration receipt reused for another role".into());
                        }
                        Ok(())
                    };
                for j in [left, right] {
                    for (probe, sample, _) in j.reviews() {
                        bind(&sample.source, "review", probe.factor, &probe.context)?;
                        let identity = (&probe.context, &probe.predictions, sample);
                        if reviews
                            .insert(&s.factors[probe.factor].id, identity)
                            .is_some_and(|old| old != identity)
                        {
                            return Err("different class controls for matched trials".into());
                        }
                    }
                    for p in j.purchases() {
                        let probe = &s.pool[p.probe];
                        bind(p.source, "purchase", probe.factor, &probe.context)?;
                        let key = (&s.factors[probe.factor].id, &probe.context);
                        let reading = (p.source, p.value);
                        if seen.insert(key, reading).is_some_and(|v| v != reading) {
                            return Err("changed measurement between arms".into());
                        }
                    }
                    evidence.extend(credit::sources(j));
                }
                let mut audit = BTreeMap::new();
                for (i, (f, test)) in s.factors.iter().zip(&pair.challenges).enumerate() {
                    if !valid(&test.receipt)
                        || test.predictions.len() != f.models.len()
                        || test.observed.as_deref().is_some_and(|v| !valid(v))
                        || test.predictions.iter().flatten().any(|v| !valid(v))
                        || [left, right]
                            .iter()
                            .any(|j| credit::sources(j).any(|p| p == test.receipt))
                    {
                        return Err("invalid or reused challenge".into());
                    }
                    bind(&test.receipt, "challenge", i, "")?;
                    evidence.insert(test.receipt.as_str());
                    audit.insert(&f.id, test);
                    let h = counts.entry(f.id.clone()).or_default();
                    let (delta, novel, repeated, recovered) = pair.score(i);
                    h.classes[order] += delta;
                    h.novel += novel;
                    if delta > 0 {
                        wins.insert(&f.id);
                    }
                    if repeated {
                        repeats.insert(&f.id);
                    }
                    if recovered {
                        recoveries.insert(&f.id);
                    }
                }
                let mut keys = s
                    .pool
                    .iter()
                    .map(|p| (&s.factors[p.factor].id, &p.context, &p.predictions))
                    .collect::<Vec<_>>();
                keys.sort();
                let id = crate::digest(&(&keys, &audit));
                if order == 0 {
                    if keys.iter().any(|(f, c, _)| !contexts.insert((*f, *c))) {
                        return Err("repeated calibration context".into());
                    }
                    identity = Some(id);
                } else if identity.as_ref() != Some(&id) || !reversed(&block[0].local.log.study, s)
                {
                    return Err("orders do not share the same controls".into());
                }
                pins.push(crate::digest(&(&left.log, &right.log, audit)));
            }
            if evidence
                .into_iter()
                .any(|x| self.reserved.contains(x) || !reserved.insert(x))
            {
                return Err("overlapping calibration evidence".into());
            }
            for (name, h) in &mut counts {
                h.wins += usize::from(wins.contains(name));
                h.repeated += usize::from(repeats.contains(name));
                h.recovered += usize::from(recoveries.contains(name));
            }
        }
        self.reserved.extend(reserved);
        self.calibration = Some(Calibration {
            transfer,
            contract: expected,
            counts,
            provenance: crate::digest(&pins),
        });
        self.pins = vec![crate::digest(&(
            "conditional-transfer/v1",
            &self.pins,
            &self.calibration,
        ))];
        Ok(self)
    }

    pub fn calibration_report(&self) -> Option<Value> {
        let c = self.calibration.as_ref()?;
        let decisions = c
            .counts
            .iter()
            .map(|(name, h)| {
                (
                    name,
                    json!({
                        "history":h,"defer_retry":h.defer(),"eligible":h.transfer()
                    }),
                )
            })
            .collect::<BTreeMap<_, _>>();
        Some(
            json!({"contract":c.contract,"evidence":c.provenance,"transfer":c.transfer,"decisions":decisions,"pin":self.pins}),
        )
    }
}

impl Calibration {
    pub(super) fn matches(&self, s: &Study) -> bool {
        admissible(s) && self.contract == contract(s)
    }
    pub(super) fn defer(&self, name: &str) -> bool {
        self.counts.get(name).is_some_and(History::defer)
    }
    pub(super) fn accepts(&self, name: &str) -> bool {
        self.transfer && self.counts.get(name).is_some_and(History::transfer)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn support_must_survive_order_and_secondary_controls() {
        let mut h = History {
            wins: 1,
            classes: [1, 1],
            repeated: 1,
            ..Default::default()
        };
        assert!(!h.transfer() && !h.defer());
        h.wins += 1;
        h.repeated += 1;
        assert!(h.transfer() && h.defer());
        h.recovered = 1;
        h.novel = -1;
        assert!(!h.transfer() && !h.defer());
        h.novel = 1;
        h.classes = [-1, 4];
        assert!(!h.transfer());
        h.classes = [0, 0];
        assert!(!h.transfer());
        h.classes = [0, 1];
        assert!(h.transfer());
    }
}
