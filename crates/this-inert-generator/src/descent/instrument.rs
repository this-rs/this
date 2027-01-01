//! Versioned observation boundary for composition and research. A host supplies
//! pure typed kernels and frozen objectives. Session certifies review plans.
mod diagnosis;
mod transport;
pub use transport::Frame;
#[cfg(feature = "harness")]
mod tool;
use super::composition::{Problem, Report, Session};
pub use diagnosis::{Inquiry, Test, audit_group};
use serde::Serialize;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
pub use this_descriptor::capabilities::Capability;
#[cfg(feature = "harness")]
pub use tool::MonitorTool;

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, serde::Deserialize)]
pub struct Key {
    pub id: String,
    pub version: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, serde::Deserialize)]
pub struct Stamp {
    pub object: Key,
    pub context: String,
    pub stream: String,
    pub epoch: u64,
    pub capture: u64,
    pub tick: u64,
    pub hz: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, serde::Deserialize)]
pub struct Origin {
    pub stamp: Stamp,
    pub schema: String,
    pub digest: String,
}

struct Capture {
    origin: Origin,
    input: Value,
    now: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, serde::Deserialize)]
pub enum Kind {
    Measured,
    Estimated,
}

/// One code represents resolution / scale units. All bounds and uncertainties
/// below are in integer codes to avoid floating-point threshold drift.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, serde::Deserialize)]
pub struct Axis {
    pub phenomenon: String,
    pub unit: String,
    pub scale: u32,
    pub resolution: u32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, serde::Deserialize)]
pub struct Instrument {
    pub key: Key,
    pub schema: String,
    pub domain: String,
    pub excludes: String,
    pub operator: String,
    pub input_ports: Vec<Axis>,
    pub output: Axis,
    pub parameter: [i64; 2],
    pub uncertainty: u32,
    pub kind: Kind,
    pub cost: u32,
    pub max_age_ticks: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, serde::Deserialize)]
pub struct Request {
    pub instrument: Key,
    pub parameter: i64,
    /// Receipt ids, in port order. Only live readings of the same capture.
    pub parents: Vec<usize>,
}

/// Frozen before registration. A metric never receives this object.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Goal {
    pub objective: Key,
    pub instrument: Key,
    pub output: Axis,
    pub acceptable: [i64; 2],
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, serde::Deserialize)]
pub struct Raw {
    pub value: i64,
    pub uncertainty: u32,
    pub kind: Kind,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, serde::Deserialize)]
pub struct Receipt {
    pub origin: Origin,
    pub request: Request,
    pub executed_at: u64,
    pub cost: u32,
    pub reading: Result<Raw, String>,
    /// Content binding, not a signature. Re-evaluate the kernel to verify.
    pub proof: String,
    /// Same deterministic measurement, even when its parents were re-read.
    pub lineage: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Reference {
    pub source: Key,
    pub origin: Origin,
    pub request: Request,
    pub output: Axis,
    pub interval: [i64; 2],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub enum Decision {
    Pass,
    Reject,
    Hold,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub enum Status {
    Measured,
    Estimated,
    Unknown,
    Invalidated,
    Refused,
}

type Kernel = dyn Fn(&Value, i64, &[Raw]) -> Result<i64, String>;

struct Binding {
    spec: Instrument,
    access: Capability,
    kernel: Box<Kernel>,
}

#[derive(Serialize)]
struct Challenge {
    receipt: usize,
    reference: Reference,
    agrees: bool,
}

/// One owner per budget. Views are read-only projections, never capabilities.
/// Hosts authenticate the catalogue, snapshots and independent references.
pub struct Monitor {
    protocol: BTreeMap<Key, Goal>,
    bindings: BTreeMap<Key, Binding>,
    objects: BTreeMap<String, Capture>,
    units: u32,
    steps: u64,
    receipts: Vec<Receipt>,
    challenges: Vec<Challenge>,
    invalid: BTreeMap<usize, String>,
    diagnoses: Vec<diagnosis::Trace>,
    initial: (u32, u64),
}

fn valid(s: &str) -> bool {
    !s.trim().is_empty() && s.len() <= 1024
}
fn key(k: &Key) -> bool {
    valid(&k.id) && k.version != 0
}
fn axis(a: &Axis) -> bool {
    valid(&a.phenomenon) && valid(&a.unit) && a.resolution > 0 && a.scale > 0
}
const NATIVE: &str = "this.composition.cold/v1";

impl Monitor {
    pub fn new(goals: Vec<Goal>, units: u32, steps: u64) -> Result<Self, String> {
        let mut protocol = BTreeMap::new();
        for g in goals {
            if !key(&g.objective)
                || !key(&g.instrument)
                || !axis(&g.output)
                || g.acceptable[0] > g.acceptable[1]
                || protocol.insert(g.instrument.clone(), g).is_some()
            {
                return Err("invalid or duplicate objective".into());
            }
        }
        Ok(Self {
            protocol,
            units,
            steps,
            initial: (units, steps),
            bindings: BTreeMap::new(),
            objects: BTreeMap::new(),
            receipts: vec![],
            challenges: vec![],
            invalid: BTreeMap::new(),
            diagnoses: vec![],
        })
    }

    /// The closed execution surface has one effect: a local read. The host
    /// provides the actual grant. Unknown capability never authorizes access.
    pub fn register(
        &mut self,
        spec: Instrument,
        access: Capability,
        kernel: impl Fn(&Value, i64, &[Raw]) -> Result<i64, String> + 'static,
    ) -> Result<(), String> {
        if spec.key.id.starts_with("composition.") {
            return Err("reserved native counter".into());
        }
        self.bind(spec, access, kernel)
    }

    /// Decode the published payload against the host's versioned input type.
    /// Decoding failure is a charged refusal like other kernel errors.
    pub fn register_typed<T: serde::de::DeserializeOwned>(
        &mut self,
        spec: Instrument,
        access: Capability,
        kernel: impl Fn(T, i64, &[Raw]) -> Result<i64, String> + 'static,
    ) -> Result<(), String> {
        self.register(spec, access, move |v, parameter, parents| {
            let input = serde_json::from_value(v.clone()).map_err(|e| e.to_string())?;
            kernel(input, parameter, parents)
        })
    }

    fn bind(
        &mut self,
        spec: Instrument,
        access: Capability,
        kernel: impl Fn(&Value, i64, &[Raw]) -> Result<i64, String> + 'static,
    ) -> Result<(), String> {
        if !key(&spec.key)
            || !valid(&spec.schema)
            || !valid(&spec.domain)
            || !valid(&spec.excludes)
            || !valid(&spec.operator)
            || !axis(&spec.output)
            || spec.input_ports.len() > 32
            || !spec.input_ports.iter().all(axis)
            || spec.parameter[0] > spec.parameter[1]
            || !(1..=1000).contains(&spec.cost)
            || self.bindings.contains_key(&spec.key)
            || self
                .protocol
                .get(&spec.key)
                .is_some_and(|g| g.output != spec.output)
        {
            return Err("invalid or reused instrument version".into());
        }
        self.bindings.insert(
            spec.key.clone(),
            Binding {
                spec,
                access,
                kernel: Box::new(kernel),
            },
        );
        Ok(())
    }

    pub fn discover<'a>(
        &'a self,
        schema: &'a str,
    ) -> impl Iterator<Item = (&'a Instrument, Capability)> + 'a {
        self.bindings
            .values()
            .filter(move |b| b.spec.schema == schema)
            .map(|b| (&b.spec, b.access))
    }

    pub fn remaining(&self) -> (u32, u64) {
        (self.units, self.steps)
    }
    pub fn origin(&self, object: &str) -> Option<&Origin> {
        self.objects.get(object).map(|c| &c.origin)
    }
    pub fn receipt(&self, id: usize) -> Option<&Receipt> {
        self.receipts.get(id)
    }

    pub fn publish(&mut self, stamp: Stamp, schema: String, input: Value) -> Result<(), String> {
        if schema == NATIVE {
            return Err("use publish_report for native work".into());
        }
        self.install(stamp, schema, input)
    }

    fn install(&mut self, stamp: Stamp, schema: String, input: Value) -> Result<(), String> {
        if !key(&stamp.object)
            || !valid(&stamp.context)
            || !valid(&stamp.stream)
            || stamp.hz == 0
            || !valid(&schema)
        {
            return Err("missing object or clock".into());
        }
        let id = stamp.object.id.clone();
        if let Some(old) = self.objects.get(&id) {
            let t = &old.origin.stamp;
            if t.object.version >= stamp.object.version
                || t.stream != stamp.stream
                || t.epoch > stamp.epoch
                || (t.epoch == stamp.epoch && (t.hz != stamp.hz || old.now > stamp.tick))
            {
                return Err("stale revision or incompatible clock".into());
            }
            self.expire(&id, |_| true, "superseded capture");
        }
        let now = stamp.tick;
        let origin = Origin {
            stamp,
            schema,
            digest: crate::digest(&input),
        };
        self.objects.insert(id, Capture { origin, input, now });
        Ok(())
    }

    /// Cold composition counters must be reproduced, because Report::verify
    /// alone authenticates conclusions and bounds, not mutable work counters.
    /// Two separately bounded audit passes, outside acquisition, charged here.
    pub fn publish_report(&mut self, stamp: Stamp, p: &Problem, r: &Report) -> Result<(), String> {
        let n = r.allowance();
        let debit = n.checked_mul(2).ok_or("audit overflow")?;
        if n == 0 || debit > self.steps {
            return Err("insufficient audit budget".into());
        }
        self.steps -= debit;
        if !r.verify(p, n) || Session::default().solve_with(p, n, r.strategy())? != *r {
            return Err("unreproduced report or non-cold counters".into());
        }
        let w = &r.work;
        self.install(stamp,NATIVE.into(),json!({
            "problem":p.id,"revision":p.revision,"allowance":n,
            "source":crate::digest(&format!("{p:?}")),"strategy":format!("{:?}",r.strategy()),
            "search":w.search_steps,"proposal":w.greedy_steps,"proof":w.proof_steps,
            "checks":w.checks,"evidence":r.evidence()?,
            "plan":r.plan.as_ref().map(|plan|json!({"cost":plan.cost,"bound":plan.lower_bound,"usages":plan.usages})),
            "conclusion":format!("{:?}",r.conclusion),
        }))
    }

    /// Invalidation is append-only. A later receipt can only read earlier ids.
    fn propagate(&mut self) {
        for (i, r) in self.receipts.iter().enumerate() {
            if r.reading.is_err() {
                continue;
            }
            if let Some(parent) = r
                .request
                .parents
                .iter()
                .find(|p| self.invalid.contains_key(p))
            {
                self.invalid
                    .entry(i)
                    .or_insert_with(|| format!("invalid dependency {parent}"));
            }
        }
        self.revoke_stale_reviews();
    }

    fn expire(&mut self, object: &str, expired: impl Fn(&Instrument) -> bool, why: &str) {
        for (i, r) in self.receipts.iter().enumerate() {
            if r.reading.is_ok()
                && r.origin.stamp.object.id == object
                && expired(&self.bindings[&r.request.instrument].spec)
            {
                self.invalid.entry(i).or_insert_with(|| why.into());
            }
        }
        self.propagate();
    }

    pub fn advance(&mut self, object: &Key, now: u64) -> Result<(), String> {
        let c = self.objects.get_mut(&object.id).ok_or("missing capture")?;
        if &c.origin.stamp.object != object || now < c.now {
            return Err("stale clock".into());
        }
        c.now = now;
        let age = now - c.origin.stamp.tick;
        self.expire(&object.id, |s| age > s.max_age_ticks, "expired");
        Ok(())
    }

    fn lineage(&self, origin: &Origin, q: &Request) -> String {
        let parents: Vec<_> = q
            .parents
            .iter()
            .map(|&i| self.receipts.get(i).map(|p| &p.lineage))
            .collect();
        crate::digest(&(origin, &q.instrument, q.parameter, parents))
    }

    fn binding(&self, r: &Receipt) -> String {
        let parents: Vec<_> = r
            .request
            .parents
            .iter()
            .map(|&i| self.receipts.get(i).map(|p| &p.proof))
            .collect();
        crate::digest(&(
            parents,
            &r.origin,
            &r.request,
            r.executed_at,
            &r.reading,
            r.cost,
            &r.lineage,
            self.bindings.get(&r.request.instrument).map(|b| &b.spec),
        ))
    }

    fn admit(&self, c: &Capture, q: &Request) -> Result<Vec<Raw>, String> {
        let b = self
            .bindings
            .get(&q.instrument)
            .ok_or("unregistered version")?;
        let s = &b.spec;
        if !b.access.is_allowed() {
            return Err("no read grant".into());
        }
        let lineage = self.lineage(&c.origin, q);
        if self
            .invalid
            .keys()
            .any(|&i| self.receipts[i].lineage == lineage)
        {
            return Err("withdrawn reading requires a new capture or version".into());
        }
        if s.schema != c.origin.schema
            || q.parameter < s.parameter[0]
            || q.parameter > s.parameter[1]
            || c.now - c.origin.stamp.tick > s.max_age_ticks
            || q.parents.len() != s.input_ports.len()
        {
            return Err("outside schema, parameter, arity or time bounds".into());
        }
        q.parents
            .iter()
            .zip(&s.input_ports)
            .map(|(&id, port)| {
                let r = self.receipt(id).ok_or("missing dependency")?;
                let reading = r.reading.as_ref().map_err(|_| "refused dependency")?;
                if self.invalid.contains_key(&id)
                    || r.origin != c.origin
                    || self.bindings[&r.request.instrument].spec.output != *port
                    || (s.kind == Kind::Measured
                        && (reading.kind == Kind::Estimated || reading.uncertainty != 0))
                {
                    return Err("invalid port, estimate or capture".into());
                }
                Ok(reading.clone())
            })
            .collect()
    }

    /// Returns an id even for a refusal on a known capture. Preflight costs
    /// zero. Once the operator starts its full declared price is charged.
    pub fn observe(&mut self, object: &Key, q: Request) -> Result<usize, String> {
        let c = self.objects.get(&object.id).ok_or("unknown object")?;
        if &c.origin.stamp.object != object {
            return Err("stale object".into());
        }
        let mut cost = 0;
        let reading = self.admit(c, &q).and_then(|parents| {
            let b = &self.bindings[&q.instrument];
            let spec = &b.spec;
            if spec.cost > self.units {
                return Err("instrument budget exhausted".into());
            }
            cost = spec.cost;
            self.units -= cost;
            let value = (b.kernel)(&c.input, q.parameter, &parents)?;
            Ok(Raw {
                value,
                uncertainty: spec.uncertainty,
                kind: spec.kind,
            })
        });
        let lineage = self.lineage(&c.origin, &q);
        let conflict = reading.is_ok()
            && self
                .receipts
                .iter()
                .any(|old| old.lineage == lineage && old.reading.is_ok() && old.reading != reading);
        let id = self.receipts.len();
        let mut receipt = Receipt {
            origin: c.origin.clone(),
            request: q,
            executed_at: c.now,
            cost,
            reading,
            proof: String::new(),
            lineage,
        };
        receipt.proof = self.binding(&receipt);
        self.receipts.push(receipt);
        if conflict {
            self.dispute(id, "inconsistent repeated measurement");
        }
        Ok(id)
    }

    fn dispute(&mut self, id: usize, why: &str) {
        let disputed = &self.receipts[id];
        for (i, r) in self.receipts.iter().enumerate() {
            if r.lineage == disputed.lineage && r.reading.is_ok() {
                self.invalid.entry(i).or_insert_with(|| why.into());
            }
        }
        self.propagate();
    }

    /// Independent, explicitly requested cold replay. Each distinct dependency
    /// is checked once and the caller supplies the audit allowance.
    pub fn verify(&self, id: usize, mut allowance: u32) -> bool {
        let mut todo = BTreeSet::from([id]);
        while let Some(i) = todo.pop_last() {
            let Some(r) = self.receipt(i) else {
                return false;
            };
            if self.invalid.contains_key(&i) || r.reading.is_err() || r.cost > allowance {
                return false;
            }
            let c = &self.objects[&r.origin.stamp.object.id];
            let Ok(parents) = self.admit(c, &r.request) else {
                return false;
            };
            let b = &self.bindings[&r.request.instrument];
            if r.origin != c.origin
                || self.binding(r) != r.proof
                || self.lineage(&r.origin, &r.request) != r.lineage
                || r.cost != b.spec.cost
                || crate::digest(&c.input) != r.origin.digest
            {
                return false;
            }
            allowance -= r.cost;
            let fresh = (b.kernel)(&c.input, r.request.parameter, &parents);
            if fresh.map(|value| Raw {
                value,
                kind: b.spec.kind,
                uncertainty: b.spec.uncertainty,
            }) != r.reading
            {
                return false;
            }
            todo.extend(&r.request.parents);
        }
        true
    }

    /// Bind independent evidence after acquisition. A disjoint interval
    /// disputes this premise and all descendants, never its siblings.
    pub fn challenge(&mut self, id: usize, reference: Reference) -> Result<bool, String> {
        let r = self.receipt(id).ok_or("missing receipt")?;
        let raw = r.reading.as_ref().map_err(|_| "not observed")?;
        let spec = &self.bindings[&r.request.instrument].spec;
        if self.invalid.contains_key(&id)
            || !key(&reference.source)
            || reference.source.id == spec.key.id
            || reference.origin != r.origin
            || reference.request != r.request
            || reference.output != spec.output
            || reference.interval[0] > reference.interval[1]
            || self
                .challenges
                .iter()
                .any(|a| a.receipt == id && a.reference.source == reference.source)
        {
            return Err("unbound, stale or duplicate reference".into());
        }
        let [lo, hi] = interval(raw);
        // Two references may each overlap a broad reading yet contradict
        // each other. Intersect all evidence for this deterministic lineage.
        let (lo, hi) = self
            .challenges
            .iter()
            .filter(|a| self.receipts[a.receipt].lineage == r.lineage)
            .fold((lo, hi), |(lo, hi), a| {
                let [left, right] = a.reference.interval.map(i128::from);
                (lo.max(left), hi.min(right))
            });
        let agrees =
            lo <= i128::from(reference.interval[1]) && hi >= i128::from(reference.interval[0]);
        if !agrees {
            self.dispute(id, "contradictory reference");
        }
        self.challenges.push(Challenge {
            receipt: id,
            reference,
            agrees,
        });
        Ok(agrees)
    }

    pub fn status(&self, id: usize) -> Status {
        if self.invalid.contains_key(&id) {
            return Status::Invalidated;
        }
        match self.receipt(id).map(|r| &r.reading) {
            None => Status::Unknown,
            Some(Err(_)) => Status::Refused,
            Some(Ok(r)) => match r.kind {
                Kind::Measured => Status::Measured,
                Kind::Estimated => Status::Estimated,
            },
        }
    }

    /// The external rule is conservative over the complete error interval.
    /// A proxy can trigger a precautionary veto but never a pass.
    pub fn decision(&self, id: usize) -> Decision {
        let Some(r) = self.receipt(id) else {
            return Decision::Hold;
        };
        let Some(g) = self.protocol.get(&r.request.instrument) else {
            return Decision::Hold;
        };
        let Ok(raw) = &r.reading else {
            return Decision::Hold;
        };
        if self.invalid.contains_key(&id)
            || !self.challenges.iter().any(|x| x.receipt == id && x.agrees)
        {
            return Decision::Hold;
        }
        let [a, b] = interval(raw);
        let [lo, hi] = g.acceptable.map(i128::from);
        if b < lo || a > hi {
            Decision::Reject
        } else if a >= lo
            && b <= hi
            && raw.kind == Kind::Measured
            && self.challenges.iter().any(|c| {
                c.receipt == id
                    && c.agrees
                    && c.reference.interval[0] >= g.acceptable[0]
                    && c.reference.interval[1] <= g.acceptable[1]
            })
        {
            Decision::Pass
        } else {
            Decision::Hold
        }
    }

    fn row(&self, origin: &Origin, k: &Key, id: Option<usize>) -> Value {
        let spec = self.bindings.get(k).map(|b| &b.spec);
        let r = id.and_then(|i| self.receipt(i));
        let raw = r.and_then(|r| r.reading.as_ref().ok());
        let reason = id
            .and_then(|i| self.invalid.get(&i))
            .or_else(|| r.and_then(|r| r.reading.as_ref().err()));
        let t = &origin.stamp;
        json!({"object":t.object.id,"revision":t.object.version,"epoch":t.epoch,"tick":t.tick,
            "origin":origin,"instrument":k.id,"version":k.version,"unit":spec.map_or("",|s|&s.output.unit),
            "value":raw.map(|v|v.value),"uncertainty":spec.map_or(0,|s|s.uncertainty),"receipt":id,
            "status":id.map_or(Status::Unknown,|i|self.status(i)),
            "decision":id.map_or(Decision::Hold,|i|self.decision(i)),
            "reason":reason.map_or("",String::as_str),"proof":r.map_or("",|r|&r.proof),"cost":r.map_or(0,|r|r.cost),
            "interval":raw.map(|v|interval(v).map(|n|n.to_string())),"goal":self.protocol.get(k)})
    }

    /// Project the same receipt and current row as view(), without exporting
    /// unrelated objects. This read does not run an operator or grant access.
    pub fn inspect_receipt(&self, id: usize) -> Option<Value> {
        let r = self.receipt(id)?;
        Some(
            json!({"schema":"this.monitor/1","row":self.row(&r.origin,&r.request.instrument,Some(id)),"receipt":r}),
        )
    }

    /// One DTO for every consumer. History includes refused and stale calls.
    /// No implicit successful status for an unexecuted capability.
    pub fn view(&self) -> Value {
        let mut rows = vec![];
        let mut seen = BTreeSet::new();
        for (i, r) in self.receipts.iter().enumerate() {
            seen.insert((&r.origin.stamp.object, &r.request.instrument));
            rows.push(self.row(&r.origin, &r.request.instrument, Some(i)));
        }
        for c in self.objects.values() {
            for (s, _) in self.discover(&c.origin.schema) {
                if !seen.contains(&(&c.origin.stamp.object, &s.key)) {
                    rows.push(self.row(&c.origin, &s.key, None))
                }
            }
        }
        let diagnoses: Vec<_> = (0..self.diagnoses.len())
            .map(|i| self.explain(i).expect("local trace"))
            .collect();
        let tools: Vec<_> = self
            .bindings
            .values()
            .map(|b| json!({"contract":b.spec,"access":b.access,"effect":"local-read"}))
            .collect();
        json!({"schema":"this.monitor/1","initial":self.initial,"units_left":self.units,"steps_left":self.steps,
            "goals":self.protocol.values().collect::<Vec<_>>(),
            "tools":tools,"rows":rows,"receipts":self.receipts,"references":self.challenges,"diagnoses":diagnoses,
            "native_reports":self.objects.values().filter(|c|c.origin.schema==NATIVE)
                .map(|c|(&c.origin,&c.input)).collect::<Vec<_>>(),
            "clocks":self.objects.values().map(|c|(&c.origin,c.now)).collect::<Vec<_>>()})
    }
}

fn interval(r: &Raw) -> [i128; 2] {
    let x = i128::from(r.value);
    let u = i128::from(r.uncertainty);
    [x - u, x + u]
}

/// Built-in work counters use exactly the same host interface as any sensor.
pub fn counter(name: &str) -> Result<Instrument, String> {
    if !matches!(name, "search" | "proposal" | "proof" | "checks") {
        return Err("unknown counter".into());
    }
    Ok(Instrument {
        key: Key {
            id: format!("composition.{name}"),
            version: 1,
        },
        schema: NATIVE.into(),
        domain: "cold native composition with exact replay".into(),
        excludes: "wall time, warm cache".into(),
        operator: format!("Report::work.{name}"),
        input_ports: vec![],
        output: Axis {
            phenomenon: name.into(),
            unit: if name == "checks" { "checks" } else { "steps" }.into(),
            scale: 1,
            resolution: 1,
        },
        parameter: [0, 0],
        uncertainty: 0,
        kind: Kind::Measured,
        cost: 1,
        max_age_ticks: 0,
    })
}

impl Monitor {
    pub fn register_counter(
        &mut self,
        name: &'static str,
        access: Capability,
    ) -> Result<(), String> {
        self.bind(counter(name)?, access, move |v, _, _| {
            v[name].as_i64().ok_or("counter outside i64".into())
        })
    }
}
