//! Joint evidence never relaxes the same-origin rule on raw sensor ports.
use super::*;
use crate::descent::composition::{Conclusion, Part, Variant};
use serde::Deserialize;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Group {
    plan: Cover,
    receipts: Vec<usize>,
    accepted: Option<bool>,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Cover {
    version: u32,
    winner: usize,
    units: u32,
    reserved_steps: u64,
    incompatible: Vec<Vec<usize>>,
    // One row per rival, in model order (winner omitted).
    separators: Vec<Vec<usize>>,
    selected: Vec<usize>,
    cost: Option<u64>,
    status: String,
    certificate: Value,
}
impl Cover {
    fn solve(
        ts: &[&Experiment],
        winner: usize,
        units: u32,
        slice: u64,
        incompatible: &[Vec<usize>],
        audit: bool,
    ) -> Result<Self, String> {
        if !(1..=32).contains(&ts.len())
            || !(1..=10_000_000).contains(&slice)
            || incompatible.len() > 256
        {
            return Err("invalid review limits".into());
        }
        let n = ts[0].predictions.len();
        if !(2..=32).contains(&n)
            || winner >= n
            || ts
                .iter()
                .any(|e| e.factor != 0 || e.predictions.len() != n || !(1..=1000).contains(&e.cost))
        {
            return Err("invalid forecast family".into());
        }
        let mut p = Problem {
            id: "independent-review-v1".into(),
            revision: 1,
            ..Problem::default()
        };
        for row in incompatible {
            if row.is_empty()
                || row.len() > ts.len()
                || row.iter().any(|&i| i >= ts.len())
                || row.windows(2).any(|p| p[0] >= p[1])
            {
                return Err("invalid exclusion".into());
            }
            p.forbidden.push(row.iter().map(|&i| (i, 1)).collect());
        }
        for (i, e) in ts.iter().enumerate() {
            p.parts.push(Part {
                id: format!("holdout-{i}"),
                kind: "review-choice".into(),
                revision: 1,
                scale: 0,
                inputs: BTreeMap::new(),
                options: vec![
                    Variant {
                        tool: format!("skip_{i}"),
                        value: "skip".into(),
                        cost: 0,
                    },
                    Variant {
                        tool: format!("inspect_{i}"),
                        value: "inspect".into(),
                        cost: e.cost,
                    },
                ],
            });
        }
        let separators: Vec<Vec<usize>> = (0..n)
            .filter(|&j| j != winner)
            .map(|j| {
                ts.iter()
                    .enumerate()
                    .filter(|(_, t)| t.predictions[j] != t.predictions[winner])
                    .map(|(i, _)| i)
                    .collect()
            })
            .collect();
        let mut cover = Self {
            version: 1,
            winner,
            units,
            reserved_steps: slice,
            incompatible: incompatible.to_vec(),
            separators,
            selected: vec![],
            cost: None,
            status: "Indistinguishable".into(),
            certificate: Value::Null,
        };
        for row in &cover.separators {
            if row.is_empty() {
                return Ok(cover);
            }
            // Forbid skipping all witnesses against any one competitor.
            p.forbidden.push(row.iter().map(|&i| (i, 0)).collect());
        }
        let r = Session::default().solve(&p, slice)?;
        if audit && !r.verify(&p, slice) {
            return Err("invalid review proof".into());
        }
        let w = &r.work;
        cover.certificate = json!({"assignment":r.plan.as_ref().map(|x|&x.selected),"bound":r.plan.as_ref().map(|x|x.lower_bound),"steps":w.greedy_steps+w.search_steps+w.proof_steps,"checks":w.checks,"evidence":r.evidence()?});
        cover.status = match (&r.conclusion, &r.plan) {
            (Conclusion::Impossible, _) => "Incompatible",
            (Conclusion::Unknown, _) => "Unproved",
            (_, Some(plan)) if plan.optimal => {
                cover.cost = Some(plan.cost);
                // If the certified minimum exceeds the cap there is no affordable set.
                if plan.cost > u64::from(units) {
                    "OverBudget"
                } else {
                    cover.selected = plan
                        .selected
                        .iter()
                        .enumerate()
                        .filter_map(|(i, &pick)| (pick == 1).then_some(i))
                        .collect();
                    "Planned"
                }
            }
            _ => "Unproved",
        }
        .into();
        Ok(cover)
    }
    fn verify(&self, ts: &[&Experiment], winner: usize) -> Result<(), String> {
        if Self::solve(
            ts,
            winner,
            self.units,
            self.reserved_steps,
            &self.incompatible,
            true,
        )? != *self
        {
            return Err("detached review plan".into());
        }
        Ok(())
    }
    fn bundle(
        &self,
        ts: &[&Experiment],
        readings: &[(String, i64)],
        revision: &Value,
    ) -> Result<(Experiment, Sample), String> {
        if self.selected.is_empty() || self.selected.len() != readings.len() {
            return Err("incomplete joint evidence".into());
        }
        let chosen: Vec<_> = self.selected.iter().map(|&i| ts[i]).collect();
        let predictions = (0..chosen[0].predictions.len())
            .map(|m| {
                let codes: Vec<_> = chosen.iter().map(|t| &t.predictions[m]).collect();
                json!(codes).to_string()
            })
            .collect();
        // Canonical arrays. Bind every forecast, decision and scalar proof.
        let context = crate::digest(&("this.review/1", &chosen));
        let digest = crate::digest(&("this.review/1", &context, self, ts, revision, readings));
        let source = format!("this.review/1:{digest}");
        let values: Vec<_> = readings.iter().map(|(_, x)| x.to_string()).collect();
        Ok((
            Experiment {
                factor: 0,
                context,
                predictions,
                cost: chosen.iter().map(|e| e.cost).sum(),
            },
            Sample {
                source,
                value: json!(values).to_string(),
            },
        ))
    }
}
fn tests(t: &Trace) -> Vec<&Experiment> {
    t.forecasts.iter().map(|f| &f.experiment).collect()
}
impl Monitor {
    /// Admit only live qualifications. Reserve all underlying proof identities
    /// for the entire borrow, including discovery and joint controls.
    pub fn transfer_credit(
        &self,
        ids: &[usize],
    ) -> Result<crate::descent::research::TransferCredit<'_>, String> {
        if !(1..=32).contains(&ids.len()) {
            return Err("invalid donor count".into());
        }
        let mut donors = vec![];
        let mut links = vec![];
        for &id in ids {
            donors.push(self.journal(id)?);
            let t = &self.diagnoses[id];
            links.push(
                t.revision
                    .iter()
                    .flat_map(|x| &x.support)
                    .chain(t.forecasts.iter().filter_map(|f| f.receipt.as_ref()))
                    .map(|&i| self.receipts[i].proof.as_str())
                    .collect(),
            );
        }
        crate::descent::research::TransferCredit::from_linked(&donors, Some(&links))
    }

    /// Freeze a minimum-cost review of one conditional model against all
    /// original rivals. Positions refer to forecast order, not receipt ids.
    /// Does not execute any measurement. No certified affordable plan yields [].
    pub fn plan_review(&mut self, id: usize, units: u32, slice: u64) -> Result<Vec<usize>, String> {
        self.plan_review_constrained(id, units, slice, &[])
    }
    /// A sorted tuple forbids taking all its members together (e.g. destructive
    /// measurements or mutually exclusive interventions).
    pub fn plan_review_constrained(
        &mut self,
        id: usize,
        units: u32,
        slice: u64,
        incompatible: &[Vec<usize>],
    ) -> Result<Vec<usize>, String> {
        let journal = self.journal(id)?;
        let t = &self.diagnoses[id];
        if t.group.is_some()
            || t.forecasts.is_empty()
            || t.forecasts.iter().any(|f| f.receipt.is_some())
        {
            return Err("review requires unconsumed forecasts".into());
        }
        let Some(&[winner]) = journal.live(0) else {
            return Ok(vec![]);
        };
        if !(1..=10_000_000).contains(&slice) || slice > self.steps {
            return Err("invalid review allowance".into());
        }
        for f in &t.forecasts {
            let c = &self.objects[&f.origin.stamp.object.id];
            let spec = &self.bindings[&f.request.instrument].spec;
            if c.origin != f.origin
                || f.prediction.is_none()
                || spec.kind != Kind::Measured
                || spec.uncertainty != 0
                || self.receipts.iter().any(|r| r.origin == f.origin)
            {
                return Err("requires fresh exact acquisitions".into());
            }
            self.admit(c, &f.request)?;
        }
        self.steps -= slice;
        let t = &mut self.diagnoses[id];
        let plan = Cover::solve(
            &tests(t),
            winner,
            units.min(self.units),
            slice,
            incompatible,
            false,
        )?;
        let selected = plan.selected.clone();
        t.group = Some(Group {
            plan,
            receipts: vec![],
            accepted: None,
        });
        Ok(selected)
    }
    /// No purchase here. The exact ordered original receipts must all have
    /// point references. Any false component refutes the group.
    pub fn review_group(&mut self, id: usize, receipts: &[usize]) -> Result<bool, String> {
        self.journal(id)?;
        let t = &self.diagnoses[id];
        let g = t.group.as_ref().ok_or("missing joint plan")?;
        if g.accepted.is_some() || g.plan.selected.len() != receipts.len() || receipts.is_empty() {
            return Err("requires the complete unused plan".into());
        }
        let mut readings = vec![];
        for (&idx, &rid) in g.plan.selected.iter().zip(receipts) {
            let f = &t.forecasts[idx];
            let value = self.exact_review(t, rid)?;
            let r = &self.receipts[rid];
            if f.origin != r.origin || f.request != r.request || f.experiment.cost != r.cost {
                return Err("wrong capture, order, cost or operator".into());
            }
            readings.push((r.proof.clone(), value));
        }
        let (experiment, sample) = g.plan.bundle(&tests(t), &readings, &json!(t.revision))?;
        let t = &mut self.diagnoses[id];
        let accepted = t.journal.review(experiment, sample)?;
        let g = t.group.as_mut().unwrap();
        for ((&idx, &rid), (_, v)) in g.plan.selected.iter().zip(receipts).zip(readings) {
            let f = &mut t.forecasts[idx];
            f.receipt = Some(rid);
            f.counterexample = f.prediction != Some(v);
        }
        g.receipts = receipts.to_vec();
        g.accepted = Some(accepted);
        Ok(accepted)
    }
    pub(super) fn replay_group<'a>(
        &self,
        t: &Trace,
        reviews: &mut impl Iterator<Item = (&'a Experiment, &'a Sample, bool)>,
    ) -> Result<(), String> {
        let Some(g) = &t.group else { return Ok(()) };
        let probes = tests(t);
        let Some(&[winner]) = t.journal.live(0) else {
            return Err("ambiguous review target".into());
        };
        g.plan.verify(&probes, winner)?;
        if let Some(accepted) = g.accepted {
            let mut readings = vec![];
            for &rid in &g.receipts {
                readings.push((self.receipts[rid].proof.clone(), self.exact_review(t, rid)?));
            }
            let (test, sample) = g.plan.bundle(&probes, &readings, &json!(t.revision))?;
            if reviews.next() != Some((&test, &sample, accepted)) {
                return Err("detached group review".into());
            }
        }
        Ok(())
    }
    pub(in crate::descent::instrument) fn revoke_stale_reviews(&mut self) {
        for i in 0..self.diagnoses.len() {
            let t = &self.diagnoses[i];
            if t.journal.qualified(0).is_some() && self.stale(t) {
                // One factor, at most 32 training observations and one review.
                self.diagnoses[i]
                    .journal
                    .revoke(0, "review evidence invalidated".into())
                    .expect("one live review with room for its revocation");
            }
        }
    }
}

/// Audit a trusted view against the cold journal returned by OBrain.
/// This cannot reinstate evidence or grant an acquisition capability.
pub fn audit_group(
    view: &Value,
    id: usize,
    journal: &Journal,
    allowance: u64,
) -> Result<Vec<usize>, String> {
    let d = &view["diagnoses"][id];
    if view["schema"] != "this.monitor/1"
        || d["id"] != id
        || d["status"] == "Invalidated"
        || d["status"] == "Refused"
        || serde_json::from_slice::<Value>(&journal.checkpoint()?).map_err(|e| e.to_string())?
            != d["journal"]
    {
        return Err("unavailable or detached snapshot".into());
    }
    let group: Group = serde_json::from_value(d["group"].clone()).map_err(|e| e.to_string())?;
    let forecasts: Vec<Forecast> =
        serde_json::from_value(d["forecasts"].clone()).map_err(|e| e.to_string())?;
    let Some(&[winner]) = journal.live(0) else {
        return Err("ambiguous review target".into());
    };
    let probes: Vec<_> = forecasts.iter().map(|f| &f.experiment).collect();
    let plan = &group.plan;
    if plan.reserved_steps > allowance {
        return Err("offline review allowance exceeded".into());
    }
    plan.verify(&probes, winner)?;
    if group.receipts.len() != plan.selected.len()
        || group.accepted.is_none()
        || d["qualified"] != journal.qualified(0).is_some()
    {
        return Err("missing joint receipt or approval mismatch".into());
    }
    let mut readings = vec![];
    let mut ids = BTreeSet::new();
    let support = d["support"].as_array().ok_or("missing support")?;
    if support.len() != journal.rounds().count() {
        return Err("unbound acquisitions".into());
    }
    for (rid, (_, round)) in support.iter().zip(journal.rounds()) {
        let rid =
            usize::try_from(rid.as_u64().ok_or("bad support id")?).map_err(|e| e.to_string())?;
        let r = &view["receipts"][rid];
        let row = &view["rows"][rid];
        if !ids.insert(rid)
            || row["receipt"] != rid
            || row["status"] != "Measured"
            || row["proof"] != round.sample.source
            || r["proof"] != round.sample.source
            || r["cost"] != round.cost
            || r["reading"]["Ok"]["value"] != row["value"]
            || row["value"]
                .as_i64()
                .is_none_or(|v| v.to_string() != round.sample.value)
        {
            return Err("unbound support".into());
        }
    }
    for (&i, &rid) in plan.selected.iter().zip(&group.receipts) {
        let f = &forecasts[i];
        let r: Receipt =
            serde_json::from_value(view["receipts"][rid].clone()).map_err(|e| e.to_string())?;
        let row = &view["rows"][rid];
        let value = r.reading.as_ref().map_err(|_| "refused joint evidence")?;
        let spec: Instrument = serde_json::from_value(
            view["tools"]
                .as_array()
                .ok_or("missing tools")?
                .iter()
                .find(|s| s["contract"]["key"] == json!(r.request.instrument))
                .ok_or("missing tool")?["contract"]
                .clone(),
        )
        .map_err(|e| e.to_string())?;
        let point = view["references"]
            .as_array()
            .ok_or("missing references")?
            .iter()
            .any(|a| {
                let reference = &a["reference"];
                a["receipt"] == rid
                    && a["agrees"] == true
                    && reference["interval"] == json!([value.value, value.value])
                    && reference["origin"] == json!(r.origin)
                    && reference["request"] == json!(r.request)
                    && reference["output"] == json!(spec.output)
                    && reference["source"]["id"]
                        .as_str()
                        .is_some_and(|s| valid(s) && s != spec.key.id)
            });
        if !point
            || !ids.insert(rid)
            || row["receipt"] != rid
            || row["status"] != "Measured"
            || row["proof"] != r.proof
            || row["value"] != value.value
            || r.request != f.request
            || r.origin != f.origin
            || f.receipt != Some(rid)
            || f.accepted.is_some()
            || value.kind != Kind::Measured
            || value.uncertainty != 0
            || r.cost != spec.cost
            || r.cost != f.experiment.cost
            || f.experiment.context != crate::digest(&(&r.origin, &spec, &r.request))
            || f.prediction != journal.predict(&f.experiment).and_then(|v| v.parse().ok())
            || f.counterexample != (f.prediction != Some(value.value))
        {
            return Err("unbound reviewed reading".into());
        }
        readings.push((r.proof, value.value));
    }
    let revision = &d["revision"];
    if !revision.is_null() {
        let discovery = revision["support"]
            .as_array()
            .ok_or("missing discovery links")?;
        let proofs = revision["proofs"]
            .as_array()
            .ok_or("missing discovery proofs")?;
        if discovery.len() != proofs.len() || discovery.is_empty() {
            return Err("invalid discovery set".into());
        }
        for (rid, proof) in discovery.iter().zip(proofs) {
            let rid = usize::try_from(rid.as_u64().ok_or("missing discovery id")?)
                .map_err(|e| e.to_string())?;
            if !ids.insert(rid)
                || view["rows"][rid]["status"] != "Measured"
                || view["receipts"][rid]["proof"] != *proof
            {
                return Err("unavailable discovery".into());
            }
        }
    }
    let (experiment, sample) = plan.bundle(&probes, &readings, revision)?;
    let mut reviews = journal.reviews();
    if reviews.next() != Some((&experiment, &sample, group.accepted.unwrap()))
        || reviews.next().is_some()
    {
        return Err("unbound joint review".into());
    }
    Ok(group.receipts)
}
