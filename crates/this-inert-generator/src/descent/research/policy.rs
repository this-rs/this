use super::*;
use crate::descent::composition::Port;

/// Pure, versioned proposal operators. A composition is the intersection of
/// their admissible probes. Each constituent receives the observed yield.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum Method {
    Diversify,
    Unify,
    Specialize,
    Refute,
    Transfer,
    Refine,
}

#[derive(Clone, Debug, Serialize)]
struct Candidate {
    probe: usize,
    n: u32,
    worst: u32,
    separated: u32,
    methods: Vec<Method>,
    cost: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    credit: Option<credit::Yield>,
    #[serde(skip_serializing_if = "Option::is_none")]
    allocation: Option<Value>,
}

impl Candidate {
    fn new(index: usize, p: &Experiment, models: &[usize]) -> Self {
        let n = models.len() as u32;
        let mut bins = BTreeMap::new();
        for &i in models {
            *bins.entry(&p.predictions[i]).or_insert(0u32) += 1;
        }
        let worst = bins.values().copied().max().unwrap_or_default();
        let separated = n * n - bins.values().map(|x| x * x).sum::<u32>();
        Self {
            probe: index,
            n,
            worst,
            separated,
            methods: vec![],
            credit: None,
            allocation: None,
            cost: 0,
        }
    }
    // n<=32: unequal fractions in these two keys are separated by > 1/2^21.
    fn fixed(&self) -> (u32, u32, usize) {
        (
            (self.worst << 21) / self.n,
            ((self.n * self.n - self.separated) << 21) / (self.n * self.n),
            self.probe,
        )
    }
}

pub(super) struct Choices {
    problem: Problem,
    candidates: Vec<Candidate>,
    excluded: Vec<Candidate>,
    operators: Vec<Method>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Selection {
    pub probe: usize,
    pub methods: Vec<Method>,
    pub certificate: Certificate,
    pub alternatives: Value,
}

fn port(part: usize) -> BTreeMap<String, Port> {
    BTreeMap::from([(
        "criteria".into(),
        Port {
            part,
            kind: "partition".into(),
        },
    )])
}

impl Journal {
    /// Empirical credit, never a premise. Withdrawn or invalidated evidence
    /// immediately stops influencing the proposal. Cold operators cost 10.
    pub fn penalty(&self, method: Method) -> u32 {
        let mut gain = 0;
        let mut units = 0;
        for &i in self.state.iter().flat_map(|s| &s.readings) {
            let r = self.reading(i);
            // Do not reuse marginal credit computed against a withdrawn prefix.
            let state = &self.state[self.log.study.pool[r.probe].factor];
            if r.methods.contains(&method)
                && r.depends.iter().all(|d| {
                    state.readings.contains(d) || self.state.iter().any(|s| s.review == Some(*d))
                })
            {
                units += r.cost;
                if !r.after.is_empty() {
                    gain += 20 * r.refuted.len() as u32 / r.before.len() as u32;
                }
            }
        }
        20 - gain.checked_div(units).unwrap_or(10)
    }

    #[cfg(test)]
    pub(super) fn choices(&self) -> Result<Option<Choices>, String> {
        self.proposals(None)
    }
    pub(super) fn proposals(
        &self,
        credit: Option<&TransferCredit<'_>>,
    ) -> Result<Option<Choices>, String> {
        use Method::*;
        // Lexicographic objective. The credit lies in 0..=20, so even one
        // original cost unit strictly dominates every imported preference.
        let learned = credit.and_then(|c| c.calibration.as_ref().map(|p| (c, p)));
        let scale = if learned.is_some() {
            22
        } else if credit.is_some() {
            21
        } else {
            1
        };
        let s = &self.log.study;
        let adaptive = s.policy == Policy::Adaptive;
        let mut candidates = Vec::new();
        for (index, p) in s.pool.iter().enumerate() {
            let state = &self.state[p.factor];
            let Some(parents) = self.parents(p.factor) else {
                continue;
            };
            if p.cost > self.units
                || self
                    .log
                    .events
                    .iter()
                    .any(|e| matches!(e,Event::Refused{selection,factor_wide,..} if selection.probe==index || (*factor_wide && s.pool[selection.probe].factor==p.factor)))
                || state.live.is_empty()
                || state
                    .readings
                    .iter()
                    .any(|&i| self.reading(i).probe == index)
            {
                continue;
            }
            let factor = &s.factors[p.factor];
            let full = State::initial(factor);
            let models = if adaptive { &state.live } else { &full.live };
            let mut c = Candidate::new(index, p, models);
            if adaptive {
                if c.worst < c.n {
                    c.methods.push(Diversify);
                    // Isolate a falsifiable alternative in a single measurement.
                    if models.iter().any(|&i| {
                        models
                            .iter()
                            .filter(|&&j| p.predictions[i] == p.predictions[j])
                            .count()
                            == 1
                    }) {
                        c.methods.push(Refute);
                    }
                    if !state.readings.is_empty() {
                        c.methods.push(Refine)
                    }
                } else {
                    // A fresh challenge to a consensus, including singletons.
                    c.methods.push(Refute);
                }
                // A shared mechanism has to survive another context. A regime
                // splits the same base family; neither copies the parent.
                if factor.scope == Scope::Universal {
                    c.methods.push(Unify);
                }
                if factor.scope == Scope::Regime && c.worst < c.n {
                    c.methods.push(Specialize);
                }
                if !parents.is_empty() {
                    c.methods.push(Transfer);
                }
                c.cost = 1000 * c.worst / c.n
                    + 100 * (c.n * c.n - c.separated) / (c.n * c.n)
                    + s.lambda * p.cost;
                if let Some(credit) = credit.filter(|_| learned.is_none()) {
                    let y = credit.score(s, p, models, !state.readings.is_empty());
                    c.cost = c.cost * scale + y.penalty;
                    c.credit = Some(y);
                }
            }
            candidates.push(c);
        }
        if candidates.is_empty() {
            return Ok(None);
        }
        if let Some((c, p)) = learned {
            allocate(self, &mut candidates, c, p);
        }
        if !adaptive {
            if s.policy == Policy::Fixed {
                candidates.sort_by_key(Candidate::fixed)
            }
            for (i, c) in candidates.iter_mut().enumerate() {
                c.cost = i as u32
            }
        }
        let mut problem = Problem {
            id: "research-v1".into(),
            revision: s.revision,
            ..Problem::default()
        };
        let mut excluded = Vec::new();
        let mut forbidden = vec![];
        if let Some(guard) = credit.and_then(|c| c.reserve.as_ref()) {
            let assess = guard.assess(self)?;
            let mut retained = Vec::new();
            for (k, mut c) in candidates.into_iter().enumerate() {
                let (admissible, proof) = assess(c.probe);
                c.allocation
                    .as_mut()
                    .ok_or("missing calibrated allocation")?["reserve"] = proof;
                if !admissible {
                    if guard.conditional {
                        excluded.push(c);
                        continue;
                    }
                    forbidden.push(vec![(2, k)]);
                }
                retained.push(c);
            }
            if retained.len() == forbidden.len() {
                return Err("no certified reserve action".into());
            }
            candidates = retained;
        }
        let mut operators = vec![];
        if adaptive {
            // Different lenses can cooperate, but never count the same
            // operator twice. Optional second lens pays its empirical cost
            // instead of the neutral pass-through if it can help.
            operators = [Diversify, Unify, Specialize, Refute, Transfer, Refine]
                .into_iter()
                .filter(|m| candidates.iter().any(|c| c.methods.contains(m)))
                .collect();
            let variants = operators
                .iter()
                .map(|m| Variant {
                    tool: format!("{m:?}_v1"),
                    value: format!("{m:?}"),
                    cost: self.penalty(*m) * scale,
                })
                .collect::<Vec<_>>();
            for slot in 0..2 {
                let mut options = variants.clone();
                if slot == 1 {
                    options.push(Variant {
                        tool: "pass_v1".into(),
                        value: "pass".into(),
                        cost: 12 * scale,
                    });
                }
                problem.parts.push(Part {
                    id: format!("method-{slot}"),
                    revision: 1,
                    scale: slot as u32,
                    kind: "partition".into(),
                    inputs: if slot == 0 { BTreeMap::new() } else { port(0) },
                    options,
                });
                for (j, m) in operators.iter().enumerate() {
                    for (k, c) in candidates.iter().enumerate() {
                        if !c.methods.contains(m) {
                            problem.forbidden.push(vec![(slot, j), (2, k)]);
                        }
                    }
                }
            }
            // The transfer operator is mandatory for a dependent probe.
            if let Some(t) = operators.iter().position(|m| *m == Transfer) {
                for (k, c) in candidates
                    .iter()
                    .enumerate()
                    .filter(|(_, c)| c.methods.contains(&Transfer))
                {
                    for a in 0..operators.len() {
                        for b in 0..=operators.len() {
                            if a != t
                                && b != t
                                && a != b
                                && c.methods.contains(&operators[a])
                                && operators.get(b).is_none_or(|m| c.methods.contains(m))
                            {
                                problem.forbidden.push(vec![(0, a), (1, b), (2, k)]);
                            }
                        }
                    }
                }
            }
            for i in 0..operators.len() {
                problem.forbidden.push(vec![(0, i), (1, i)]);
            }
        }
        // Preserve the exact constraint order for legacy certificates.
        problem.forbidden.extend(forbidden);
        problem.parts.push(Part {
            id: "acquire".into(),
            revision: s.revision,
            scale: 2,
            kind: "experiment".into(),
            inputs: if adaptive { port(1) } else { BTreeMap::new() },
            options: candidates
                .iter()
                .map(|c| Variant {
                    tool: format!("probe_{}", c.probe),
                    value: c.probe.to_string(),
                    cost: c.cost,
                })
                .collect(),
        });
        Ok(Some(Choices {
            problem,
            candidates,
            excluded,
            operators,
        }))
    }
}

impl Choices {
    pub fn solve(self, slice: u64, auditing: bool) -> Result<Selection, String> {
        let r = Session::default().solve(&self.problem, slice)?;
        if auditing && !r.verify(&self.problem, slice) {
            return Err("invalid selection proof".into());
        }
        let plan = r
            .plan
            .as_ref()
            .filter(|p| p.optimal)
            .ok_or("selection not certified optimal")?;
        let (&k, slots) = plan
            .selected
            .split_last()
            .ok_or("missing selected experiment")?;
        let probe = self.candidates[k].probe;
        let methods = slots
            .iter()
            .filter_map(|&i| self.operators.get(i).copied())
            .collect();
        let mut alternatives = json!({"pool":self.candidates,"operators":self.problem.parts.iter()
            .take(slots.len()).map(|p|p.options.iter().map(|v|(&v.tool,v.cost)).collect::<Vec<_>>()).collect::<Vec<_>>(),
            "forbidden":self.problem.forbidden});
        if !self.excluded.is_empty() {
            alternatives["excluded"] = json!(self.excluded);
        }
        Ok(Selection {
            probe,
            methods,
            certificate: Certificate::read(&r)?,
            alternatives,
        })
    }
}

#[cfg(test)]
impl Choices {
    pub(super) fn check_optimum(self) -> Result<(), String> {
        // Independent, tiny Cartesian oracle over the archived domains.
        let mut assignments = vec![vec![]];
        for part in &self.problem.parts {
            assignments = assignments
                .into_iter()
                .flat_map(|prefix| {
                    (0..part.options.len()).map(move |i| {
                        let mut a = prefix.clone();
                        a.push(i);
                        a
                    })
                })
                .collect();
        }
        let minimum = assignments
            .iter()
            .filter(|a| {
                !self
                    .problem
                    .forbidden
                    .iter()
                    .any(|row| row.iter().all(|&(i, k)| a[i] == k))
            })
            .map(|a| {
                a.iter()
                    .enumerate()
                    .map(|(i, &k)| self.problem.parts[i].options[k].cost)
                    .sum::<u32>()
            })
            .min()
            .unwrap();
        let solution = self.solve(1_000_000, true)?;
        assert_eq!(solution.certificate.plan["cost"], minimum);
        assert_eq!(solution.certificate.plan["bound"], minimum);
        Ok(())
    }
}

// Apply one allocation decision to the candidate list before Session::solve.
// All claims here are bounds on the supplied partitions, never predictions
// of measurement success.
fn allocate(
    j: &Journal,
    pool: &mut [Candidate],
    credit: &TransferCredit<'_>,
    learned: &allocation::Calibration,
) {
    let study = &j.log.study;
    let domain = |c: &Candidate| study.pool[c.probe].factor;
    let deferred = j
        .purchases()
        .filter(|x| x.value.is_none())
        .map(|x| study.pool[x.probe].factor)
        .filter(|&f| learned.defer(&study.factors[f].id))
        .collect::<BTreeSet<_>>();
    let useful = |c: &Candidate| c.worst < c.n && !deferred.contains(&domain(c));
    let released = !deferred.is_empty() && pool.iter().any(useful);
    let needed = j
        .state
        .iter()
        .map(|s| s.live.len().saturating_sub(1))
        .sum::<usize>();
    let covered = needed <= j.units as usize
        && 2 * study.slice * needed as u64 <= j.steps
        && j.log.events.len() + needed <= 256
        && j.state.iter().enumerate().all(|(f, state)| {
            !state.live.is_empty()
                && state.live.iter().enumerate().all(|(i, &a)| {
                    state.live[..i].iter().all(|&b| {
                        pool.iter().any(|c| {
                            let p = &study.pool[c.probe];
                            p.factor == f && p.predictions[a] != p.predictions[b]
                        })
                    })
                })
        });
    for c in pool {
        let f = domain(c);
        let id = &study.factors[f].id;
        let parked = released && !useful(c);
        let transfer = (released || covered) && useful(c) && learned.accepts(id);
        let state = &j.state[f];
        if transfer {
            let y = credit.score(
                study,
                &study.pool[c.probe],
                &state.live,
                !state.readings.is_empty(),
            );
            if y.trials > 0 {
                c.credit = Some(y);
            }
        }
        // Unit price, lambda <= 1000. Even the largest primary score with both
        // method costs is below 50,000 after scaling by 22.
        c.cost =
            c.cost * 22 + c.credit.as_ref().map_or(21, |y| y.penalty) + u32::from(parked) * 50_000;
        c.allocation = Some(json!({"remaining":j.units,"bound":needed,"covered":covered,
            "released":released,"retry":deferred.contains(&f),"parked":parked,
            "eligible":learned.accepts(id),"applied":c.credit.is_some()}));
    }
}
