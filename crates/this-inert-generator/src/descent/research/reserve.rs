//! Finite viability bounds for calibrated, unit-price experiments.
//! Compile from predictions alone. The target supplies only paid outcomes.
//! A mask denotes a set, never a distribution or an observed fact.
use super::*;
use std::collections::HashMap;

pub(super) const VERSION: &str = "refinement-reserve/1";
const DUAL: &str = "dual-reserve/1";
const CONDITIONAL: &str = "conditional-reserve/1";
const MAX_PROBES: usize = 12;
const MAX_CELLS: usize = 60_000;
const WORDS: usize = 5;
const INF: u8 = u8::MAX;

#[derive(Default, Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
struct Set([u64; WORDS]);

impl Set {
    fn insert(&mut self, i: usize) {
        self.0[i / 64] |= 1 << (i % 64);
    }
    fn with(self, rhs: Self) -> Self {
        Self(std::array::from_fn(|i| self.0[i] & rhs.0[i]))
    }
    fn without(self, rhs: Self) -> Self {
        Self(std::array::from_fn(|i| self.0[i] & !rhs.0[i]))
    }
    fn any(self) -> bool {
        self.0.iter().any(|&v| v != 0)
    }
    fn count(self) -> u32 {
        self.0.iter().map(|v| v.count_ones()).sum()
    }
    fn add(&mut self, rhs: Self) {
        for (a, b) in self.0.iter_mut().zip(rhs.0) {
            *a |= b;
        }
    }
}

// A refused probe can still split the remaining worlds but is no longer
// purchasable. Any other spent probe is constant in the current cell.
#[derive(Default, Clone, Copy, PartialEq, Eq, Hash)]
struct Cell {
    worlds: Set,
    lost: Option<usize>,
}

#[derive(Default, Serialize)]
struct FactorMasks {
    compatible: Vec<Set>,
    excluded_by_local: Vec<Set>,
    local: Set,
    targets: Set,
}

struct Cut {
    factor: usize,
    answers: [String; 2],
    positive: Set,
}

struct Panel {
    version: &'static str,
    certified: Set,
    root: Cell,
    fallible: usize,
    permanent: Set,
    transient: Set,
    axes: Vec<FactorMasks>,
    cuts: Vec<Cut>,
}

impl Panel {
    fn new(s: &Study, fallible: usize, version: &'static str) -> Result<Self, String> {
        let mut cuts = Vec::new();
        for p in &s.pool {
            let values = p.predictions.iter().cloned().collect::<BTreeSet<_>>();
            cuts.push(Cut {
                factor: p.factor,
                answers: values
                    .into_iter()
                    .collect::<Vec<_>>()
                    .try_into()
                    .map_err(|_| "reserve requires binary partitions")?,
                positive: Set::default(),
            });
        }
        let mut panel = Self {
            version,
            certified: Set::default(),
            root: Cell::default(),
            fallible,
            permanent: Set::default(),
            transient: Set::default(),
            axes: s
                .factors
                .iter()
                .map(|f| FactorMasks {
                    compatible: vec![Set::default(); f.models.len()],
                    excluded_by_local: vec![Set::default(); f.models.len()],
                    ..FactorMasks::default()
                })
                .collect(),
            cuts,
        };
        // Full product, including all models for a transient failure. A
        // permanently unreachable factor contributes one unobservable state.
        let mut n = 0;
        let profiles = [
            (false, false, false),
            (true, false, false),
            (false, true, false),
            (true, false, true),
        ];
        for (down, first_only, scoped) in profiles {
            if scoped && version != DUAL {
                continue;
            }
            let mut size = 1;
            for (f, axis) in panel.axes.iter().enumerate() {
                if !down || f != fallible {
                    size *= axis.compatible.len();
                    if n + size > 64 * WORDS {
                        return Err("reserve world limit".into());
                    }
                }
            }
            for mut code in 0..size {
                panel.root.worlds.insert(n);
                if down {
                    panel.permanent.insert(n);
                    if scoped {
                        panel.certified.insert(n);
                    }
                } else if first_only {
                    panel.transient.insert(n);
                }
                for (f, axis) in panel.axes.iter_mut().enumerate() {
                    if down && f == fallible {
                        for m in &mut axis.compatible {
                            m.insert(n);
                        }
                        continue;
                    }
                    let k = code % axis.compatible.len();
                    code /= axis.compatible.len();
                    axis.compatible[k].insert(n);
                    for (cut, p) in panel.cuts.iter_mut().zip(&s.pool) {
                        if cut.factor == f && p.predictions[k] == cut.answers[1] {
                            cut.positive.insert(n);
                        }
                    }
                }
                n += 1;
            }
        }
        Ok(panel)
    }

    fn children(&self, cell: Cell, probe: usize) -> [Cell; 4] {
        let cut = &self.cuts[probe];
        let mut ok = cell.worlds;
        if cut.factor == self.fallible {
            ok = ok.without(self.permanent);
            if cell.lost.is_none() {
                ok = ok.without(self.transient);
            }
        }
        let refused = cell.worlds.without(ok);
        [
            Cell {
                worlds: ok.without(cut.positive),
                ..cell
            },
            Cell {
                worlds: ok.with(cut.positive),
                ..cell
            },
            Cell {
                worlds: refused.without(self.certified),
                lost: cell.lost.or(Some(probe)),
            },
            Cell {
                worlds: refused.with(self.certified),
                lost: cell.lost.or(Some(probe)),
            },
        ]
    }

    fn observe(&self, cell: Cell, i: usize, y: Option<&str>) -> Result<Cell, String> {
        let index = match y {
            Some(v) => self.cuts[i]
                .answers
                .iter()
                .position(|a| a == v)
                .ok_or("answer outside partition")?,
            None => 2,
        };
        let next = self.children(cell, i)[index];
        if !next.worlds.any() || cell.lost == Some(i) {
            return Err("incompatible refusal profile or observation".into());
        }
        Ok(next)
    }

    // Traverse both native policies once per possible observation prefix.
    // These private journals are discarded. No synthetic evidence is ever
    // inserted in the monitor, target log, qualification or donor pool.
    fn reference(
        &mut self,
        j: &Journal,
        credit: Option<&TransferCredit<'_>>,
        cell: Cell,
        work: &mut Work,
        informed: bool,
    ) -> Result<(), String> {
        if j.units == 0 || (informed && cell.lost.is_some() && j.proposals(None)?.is_none()) {
            for (axis, state) in self.axes.iter_mut().zip(&j.state) {
                if credit.is_none() {
                    for (k, excluded) in axis.excluded_by_local.iter_mut().enumerate() {
                        if !state.live.contains(&k) {
                            excluded.add(cell.worlds);
                        }
                    }
                    if state.live.len() == 1 {
                        axis.local.add(cell.worlds);
                    }
                } else if state.live.len() == 1 {
                    axis.targets.add(cell.worlds.without(axis.local));
                }
            }
            return Ok(());
        }
        // A selection is a function of its paid prefix alone. Solve and
        // audit it once, then fork before receiving an observation.
        let fork = |j: &Journal| Journal {
            log: j.log.clone(),
            state: j.state.clone(),
            reserved: j.reserved.clone(),
            steps: j.steps,
            units: j.units,
            auditing: true,
        };
        let prepared = if self.version != VERSION {
            if let Some(c) = credit {
                c.check(j)?;
            }
            let mut selected = fork(j);
            let plan = selected.select(credit)?.ok_or("short reference")?;
            work.steps += plan.certificate.steps;
            work.checks += plan.certificate.checks;
            Some((selected, plan))
        } else {
            None
        };
        let mut pending = cell.worlds;
        while pending.any() {
            let mut branch = None;
            let mut observe = |i| {
                let mut outcomes = self.children(cell, i);
                if !informed {
                    // Neither historical reference receives scope. Share
                    // its selection and continuation on both outage types.
                    let certified = outcomes[3].worlds;
                    outcomes[2].worlds.add(certified);
                    outcomes[3].worlds = Set::default();
                }
                let (k, child) = outcomes
                    .into_iter()
                    .enumerate()
                    .find(|(_, c)| c.worlds.with(pending).any())
                    .expect("complete partition");
                branch = Some(child);
                let source = format!("{VERSION}/virtual/{i}");
                match self.cuts[i].answers.get(k) {
                    Some(v) => Ok(Sample {
                        source,
                        value: v.clone(),
                    }),
                    None => Err(source),
                }
            };
            let mut next;
            if let Some((selected, plan)) = &prepared {
                next = fork(selected);
                next.record_purchase(credit, plan.clone(), |i| {
                    observe(i).map_err(|s| {
                        if informed {
                            Refusal::Factor(s)
                        } else {
                            Refusal::Probe(s)
                        }
                    })
                })?
                .ok_or("incomplete reserve reference")?;
            } else {
                next = fork(j);
                next.step_observed(credit, observe)?
                    .ok_or("incomplete reserve reference")?;
            }
            let child = branch.ok_or("missing virtual observation")?;
            let p = next.purchases().last().ok_or("missing reference receipt")?;
            work.purchases += 1;
            work.steps += p.steps;
            work.checks += p.checks;
            if let Some((_, plan)) = &prepared {
                work.steps -= plan.certificate.steps;
                work.checks -= plan.certificate.checks;
            }
            pending = pending.without(child.worlds);
            self.reference(&next, credit, child, work, informed)?;
        }
        Ok(())
    }
}

#[derive(Default, Serialize)]
struct Work {
    purchases: u32,
    steps: u64,
    checks: u64,
    partitions: usize,
}

// Lexicographic: recover the calibrated gains first, then isolate other
// classes. The disjoint children of a partition have additive counts.
#[derive(Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Serialize)]
struct Score {
    recovered: u32,
    isolated: u32,
}

#[derive(Clone, Copy)]
struct Bound {
    need: u8,
    best: [Option<Score>; MAX_PROBES + 1],
}

impl Bound {
    fn leaf(panel: &Panel, u: Set) -> Self {
        let mut score = Score::default();
        for axis in &panel.axes {
            let mut n = 0;
            for (&models, &excluded) in axis.compatible.iter().zip(&axis.excluded_by_local) {
                if u.with(models).any() {
                    // A survivor must be allowed by the local reference in
                    // EVERY world reaching this leaf.
                    if u.with(excluded).any() {
                        return Self {
                            need: INF,
                            best: [None; MAX_PROBES + 1],
                        };
                    }
                    n += 1;
                }
            }
            if n == 1 {
                score.isolated += u.count();
                score.recovered += u.with(axis.targets).count();
            }
        }
        Self {
            need: 0,
            best: [Some(score); MAX_PROBES + 1],
        }
    }

    // One paid action, including refusal. Take the maximum depth but
    // require a viable continuation on *all* nonempty branches.
    fn purchase(children: impl Iterator<Item = Self>) -> Self {
        let mut out = Self {
            need: 1,
            best: [Some(Score::default()); MAX_PROBES + 1],
        };
        out.best[0] = None;
        for child in children {
            out.need = out.need.max(child.need.saturating_add(1));
            for (a, b) in out.best[1..].iter_mut().zip(child.best) {
                *a = a.zip(b).map(|(x, y)| Score {
                    recovered: x.recovered + y.recovered,
                    isolated: x.isolated + y.isolated,
                });
            }
        }
        out
    }
}

type Table = HashMap<Cell, Bound>;

fn compile(panel: &Panel, cell: Cell, table: &mut Table, work: &mut Work) -> Result<Bound, String> {
    if let Some(b) = table.get(&cell) {
        return Ok(*b);
    }
    // A structural certificate can narrow a refusal immediately even
    // when no second cut remains to expose this permanent subcell.
    if panel.version == CONDITIONAL && cell.lost.is_some() {
        let worlds = cell.worlds.with(panel.permanent);
        if worlds.any() && worlds != cell.worlds {
            compile(panel, Cell { worlds, ..cell }, table, work)?;
        }
    }
    let mut bound = Bound::leaf(panel, cell.worlds);
    for i in 0..panel.cuts.len() {
        if cell.lost == Some(i) {
            continue;
        }
        work.partitions += 1;
        let branches = panel.children(cell, i);
        // No-information reads cannot lower a minimum or improve a maximum.
        if branches.iter().any(|c| c.worlds == cell.worlds) {
            continue;
        }
        let mut children = Vec::with_capacity(4);
        for c in branches.into_iter().filter(|c| c.worlds.any()) {
            children.push(compile(panel, c, table, work)?);
        }
        let action = Bound::purchase(children.into_iter());
        bound.need = bound.need.min(action.need);
        for (v, alternative) in bound.best.iter_mut().zip(action.best) {
            *v = (*v).max(alternative);
        }
    }
    if table.len() >= MAX_CELLS {
        return Err("reserve cell limit".into());
    }
    table.insert(cell, bound);
    Ok(bound)
}

pub(super) struct Reserve {
    pub(super) conditional: bool,
    layout: String,
    minimum: u32,
    matched: Option<u32>,
    panel: Panel,
    table: Table,
    report: Value,
}

// Unlike calibration, order affects the obligations. Objective and addresses
// never affect predictions, so reuse one compilation across distinct targets.
fn layout(s: &Study) -> String {
    let order: Vec<_> = s
        .pool
        .iter()
        .map(|p| (p.factor, &p.predictions, p.cost))
        .collect();
    crate::digest(&(s.revision, &s.factors, s.policy, s.lambda, s.slice, order))
}

impl TransferCredit<'_> {
    /// Compile two reference trees without a target callback. The host must
    /// warrant the product of independent binary partitions and the following
    /// availability contract: every factor responds except possibly one,
    /// which may refuse its first purchase or every purchase. No automatic
    /// relaxation, retry, or inference of permanence from historical credit.
    /// Reference and target have one unit per read, at most twelve probes,
    /// and a complete selection/projection budget. At most 320 worlds.
    pub fn with_reserve(&self, reference: &Study, fallible: &str) -> Result<Self, String> {
        self.compile_reserve(reference, fallible, None, VERSION)
    }

    /// Keep both the calibrated reference and a local plan with the target's
    /// entire allowance. Prefer this contract when comparing equal budgets.
    /// The extra allowance does not alter calibration or its gain targets.
    pub fn with_matched_reserve(
        &self,
        reference: &Study,
        fallible: &str,
        units: u32,
    ) -> Result<Self, String> {
        self.compile_reserve(reference, fallible, Some(units), VERSION)
    }

    /// Same-budget refinement with prefiltered alternatives. An ordinary
    /// refusal retains all v1 regimes. Only a paid, host-certified factor
    /// refusal can restrict the continuation to the permanent subcell.
    pub fn with_conditional_reserve(
        &self,
        reference: &Study,
        fallible: &str,
    ) -> Result<Self, String> {
        self.compile_reserve(reference, fallible, Some(reference.units), CONDITIONAL)
    }

    /// Also preserve the local policy that receives the same factor
    /// certificate on its first refusal. Ordinary outages and transient
    /// failures remain separate obligations in the very same decision tree.
    pub fn with_dual_reserve(&self, reference: &Study, fallible: &str) -> Result<Self, String> {
        self.compile_reserve(reference, fallible, Some(reference.units), DUAL)
    }

    fn compile_reserve(
        &self,
        reference: &Study,
        fallible: &str,
        matched: Option<u32>,
        version: &'static str,
    ) -> Result<Self, String> {
        reference.validate()?;
        if self.reserve.is_some()
            || self
                .calibration
                .as_ref()
                .is_none_or(|c| !c.matches(reference))
            || matched.is_some_and(|n| n < reference.units || n as usize > reference.pool.len())
            || reference.pool.len() > MAX_PROBES
            || !(1..=reference.pool.len()).contains(&(reference.units as usize))
            || reference.steps < u64::from(reference.units) * 2 * reference.slice
        {
            return Err("unsupported reserve reference".into());
        }
        let axis = reference
            .factors
            .iter()
            .position(|f| f.id == fallible)
            .ok_or("missing fallible factor")?;
        let mut panel = Panel::new(reference, axis, version)?;
        let conditional = version != VERSION;
        let start = Journal::new(reference.clone())?;
        let mut work = Work::default();
        panel.reference(&start, None, panel.root, &mut work, false)?;
        panel.reference(&start, Some(self), panel.root, &mut work, false)?;
        if let Some(units) = matched.filter(|&n| n > reference.units) {
            let mut local = reference.clone();
            local.units = units;
            local.steps = u64::from(units) * 2 * local.slice;
            // Union the exclusions; targets were already frozen above.
            panel.reference(&Journal::new(local)?, None, panel.root, &mut work, false)?;
        }
        if version == DUAL {
            // Union the informed reference exclusions in exactly those
            // worlds which issue the paid certificate.
            let certified = Cell {
                worlds: panel.certified,
                lost: None,
            };
            panel.reference(&start, None, certified, &mut work, true)?;
        }
        let mut table = Table::new();
        let root = compile(&panel, panel.root, &mut table, &mut work)?;
        if root.best[matched.unwrap_or(reference.units) as usize].is_none() {
            return Err("infeasible local reserve".into());
        }
        let layout = layout(reference);
        let pin = crate::digest(&(
            version,
            &self.pins,
            &layout,
            reference.units,
            matched,
            axis,
            &panel.axes,
        ));
        let report = json!({"version":version,"pin":pin,"reference":reference.units,
            "fallible":fallible,"matched":matched,"worlds":panel.root.worlds.count(),"cells":table.len(),
            "need":root.need,"best":&root.best[..=reference.pool.len()],
            "preparation":work});
        let mut guarded = self.clone();
        guarded.pins = vec![pin];
        guarded.reserve = Some(std::sync::Arc::new(Reserve {
            conditional,
            layout,
            minimum: reference.units,
            matched,
            panel,
            table,
            report,
        }));
        Ok(guarded)
    }

    /// Preparation is shared offline, separate from each target's paid calls.
    pub fn reserve_report(&self) -> Option<Value> {
        Some(self.reserve.as_ref()?.report.clone())
    }
}

impl Reserve {
    pub(super) fn matches(&self, s: &Study) -> bool {
        s.grafts.is_empty()
            && self.matched.is_none_or(|n| n == s.units)
            && s.units >= self.minimum
            && s.units as usize <= s.pool.len()
            && s.steps >= 2 * s.slice * u64::from(s.units)
            && layout(s) == self.layout
    }

    pub(super) fn version(&self) -> &'static str {
        self.panel.version
    }

    fn update(
        &self,
        cell: Cell,
        i: usize,
        y: Option<&str>,
        factor_wide: bool,
    ) -> Result<Cell, String> {
        if self.panel.version == DUAL && factor_wide {
            let next = self.panel.children(cell, i)[3];
            if y.is_some() || !next.worlds.any() || !self.table.contains_key(&next) {
                return Err("unavailable certificate branch".into());
            }
            return Ok(next);
        }
        let mut next = self.panel.observe(cell, i, y)?;
        if factor_wide {
            if !self.conditional || y.is_some() || self.panel.cuts[i].factor != self.panel.fallible
            {
                return Err("unsupported factor certificate".into());
            }
            next.worlds = next.worlds.with(self.panel.permanent);
            if !next.worlds.any() || !self.table.contains_key(&next) {
                return Err("incompatible factor certificate".into());
            }
        }
        Ok(next)
    }

    fn prefix(&self, j: &Journal) -> Result<Cell, String> {
        if j.log.events.len() != j.purchases().count() {
            return Err("reserve requires a continuous, unrevised purchase prefix".into());
        }
        j.purchases().try_fold(self.panel.root, |cell, p| {
            self.update(cell, p.probe, p.value, p.factor_wide)
        })
    }

    pub(super) fn accepts(
        &self,
        j: &Journal,
        i: usize,
        y: Option<&str>,
        factor_wide: bool,
    ) -> bool {
        self.prefix(j)
            .and_then(|cell| self.update(cell, i, y, factor_wide))
            .is_ok()
    }

    pub(super) fn assess<'a>(
        &'a self,
        j: &Journal,
    ) -> Result<impl Fn(usize) -> (bool, Value) + 'a, String> {
        if j.log.transfer.as_ref().map_or(0, |m| m.steps.len()) != j.log.events.len() {
            return Err("unprotected prefix".into());
        }
        let cell = self.prefix(j)?;
        let b = j.units as usize;
        let optimum = self.table[&cell].best[b].ok_or("no viable continuation")?;
        Ok(move |i| {
            let children = self.panel.children(cell, i);
            let action = Bound::purchase(
                children
                    .iter()
                    .filter(|c| c.worlds.any())
                    .map(|c| self.table[c]),
            );
            let admissible = action.best[b] == Some(optimum);
            let need = (action.need != INF).then_some(action.need);
            let margin = need.map(|n| b as i32 - i32::from(n));
            let branches = children.map(|c| {
                if !c.worlds.any() {
                    return Value::Null;
                }
                let n = self.table[&c].need;
                json!({"worlds":c.worlds.count(),"need":(n!=INF).then_some(n)})
            });
            (
                admissible,
                json!({"version":self.version(),"remaining":b,"need":need,
            "margin":margin,"branches":&branches[..if self.version()==DUAL {4}else{3}],"score":action.best[b],
            "optimum":optimum,"admissible":admissible}),
            )
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn grid() -> Study {
        Study {
            objective: "laboratory".into(),
            revision: 1,
            factors: vec![Factor {
                id: "ordinal".into(),
                scope: Scope::Parameter,
                models: vec!["a".into(), "b".into(), "c".into()],
            }],
            pool: (0..2)
                .map(|k| Experiment {
                    factor: 0,
                    context: k.to_string(),
                    predictions: (0..3).map(|i| (i > k).to_string()).collect(),
                    cost: 1,
                })
                .collect(),
            grafts: vec![],
            policy: Policy::Adaptive,
            lambda: 1,
            units: 2,
            steps: 4_000_000,
            slice: 1_000_000,
        }
    }

    #[test]
    fn losing_the_only_separating_cut_is_not_just_an_extra_read() -> Result<(), String> {
        let study = grid();
        let mut panel = Panel::new(&study, 0, VERSION)?;
        let refused = panel.observe(panel.root, 0, None)?;
        let ambiguous = panel.observe(refused, 1, Some("false"))?;
        assert_eq!(ambiguous.worlds.count(), 2);
        // Distinguishing a from b is mandatory. Their only separating
        // partition is the one no longer available.
        panel.axes[0].excluded_by_local[1] = panel.axes[0].compatible[0].with(panel.transient);
        let other = panel.observe(panel.root, 1, None)?;
        assert_eq!(
            compile(&panel, other, &mut Table::new(), &mut Work::default())?.need,
            1
        );
        let bound = compile(&panel, refused, &mut Table::new(), &mut Work::default())?;
        assert_eq!(bound.need, INF);
        assert!(bound.best.iter().all(Option::is_none));
        assert!(panel.observe(ambiguous, 0, Some("true")).is_err());
        assert!(panel.observe(ambiguous, 1, None).is_err());
        Ok(())
    }

    #[test]
    fn preparation_rejects_nonbinary_and_oversized_products() {
        let mut s = grid();
        s.pool[0].predictions[2] = "third".into();
        assert!(Panel::new(&s, 0, VERSION).is_err());
        let mut s = grid();
        for k in 0..5 {
            let mut factor = s.factors[0].clone();
            factor.id = k.to_string();
            s.factors.push(factor);
        }
        assert!(Panel::new(&s, 0, VERSION).is_err());
    }
}
