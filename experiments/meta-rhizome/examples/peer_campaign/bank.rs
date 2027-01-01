//! Trusted host for fixed producer frames. References never enter a Study.
use super::*;
use this_inert_generator::descent::instrument::*;

#[derive(Deserialize)]
pub struct Grid {
    pub cuts: [i64; 4],
    pub novel: i64,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Packet {
    frame: Frame,
    oracle: i64,
}

pub struct Reading {
    pub proof: String,
    pub value: Option<i64>,
    pub conflict: bool,
    pub factor_wide: bool,
    packet: Value,
}
impl Reading {
    pub fn sample(&self) -> Result<Sample, String> {
        self.value
            .map(|n| Sample {
                source: self.proof.clone(),
                value: n.to_string(),
            })
            .ok_or_else(|| self.proof.clone())
    }
}

pub struct Bank {
    pub holdout: bool,
    pub fresh: bool,
    pub grid: BTreeMap<&'static str, Vec<Grid>>,
    records: BTreeMap<String, Reading>,
    pub monitor: Value,
    pub digest: String,
}

fn key(id: &str) -> Key {
    Key {
        id: id.into(),
        version: 1,
    }
}

fn contract(name: &str, number: bool) -> Instrument {
    let (phenomenon, unit) = match name {
        "brain" => ("inclusive spending cap", "EUR cent"),
        "3d" => ("uptake at excess supply", "nL"),
        "game" => ("peak vertical excursion", "mm"),
        _ => unreachable!(),
    };
    let id = format!("{name}.{}", if number { "magnitude" } else { "challenge" });
    Instrument {
        key: key(&id),
        schema: format!("peer/{id}/1"),
        domain: phenomenon.into(),
        excludes: "unmodelled physics, free dialogue and intervention".into(),
        operator: if number {
            "reserved magnitude"
        } else {
            "inclusive threshold response"
        }
        .into(),
        input_ports: vec![],
        output: Axis {
            phenomenon: phenomenon.into(),
            unit: if number { unit } else { "bit" }.into(),
            scale: 1,
            resolution: 1,
        },
        parameter: [0, 0],
        kind: Kind::Measured,
        uncertainty: 0,
        cost: 1,
        max_age_ticks: 0,
    }
}

fn slot(fresh: bool, holdout: bool, name: &str, i: usize, p: usize) -> String {
    let group = if fresh {
        "fresh"
    } else if holdout {
        "holdout"
    } else {
        "run"
    };
    format!("{name}/{group}-{i}-{p}")
}

impl Bank {
    // A shifted triplet uses immutable producer identities. The trial
    // number encodes shift*24 + original Brain row only for the fresh bank.
    pub fn index(&self, name: &str, i: usize) -> usize {
        if self.fresh && i >= 24 {
            let axis = NAMES
                .iter()
                .position(|&n| n == name)
                .expect("known producer");
            (i % 24 + axis * (i / 24)) % 24
        } else {
            i
        }
    }

    pub fn address(&self, name: &str, i: usize, p: usize) -> String {
        slot(self.fresh, self.holdout, name, self.index(name, i), p)
    }
    pub fn load() -> Result<Self, String> {
        Self::panel(false)
    }
    pub fn panel(holdout: bool) -> Result<Self, String> {
        Self::cohort(holdout, false)
    }
    pub fn fresh() -> Result<Self, String> {
        Self::cohort(true, true)
    }
    fn cohort(holdout: bool, fresh: bool) -> Result<Self, String> {
        let count = if holdout { 24 } else { 18 };
        let size = count * 18;

        // One-off metrology on immutable packets. A policy buys access to
        // the receipt through the Journal only after selection.
        let mut m = Monitor::new(vec![], size as u32, 0)?;
        let mut grid = BTreeMap::new();
        let mut records = BTreeMap::new();
        for name in NAMES {
            let source = Path::new(env!("CARGO_MANIFEST_DIR")).join(if fresh {
                "allocation/fresh"
            } else if holdout {
                "allocation"
            } else {
                "peer"
            });
            let cases: Vec<Grid> = serde_json::from_slice(
                &fs::read(source.join(format!("cases/{name}.json"))).map_err(err)?,
            )
            .map_err(err)?;
            if cases.len() != count
                || cases.iter().any(|g| {
                    g.cuts[0] <= 0
                        || g.cuts.windows(2).any(|p| p[0] >= p[1])
                        || g.cuts.contains(&g.novel)
                        || g.novel <= 0
                })
            {
                return Err("invalid ordinal grid".into());
            }
            grid.insert(name, cases);
            for num in [false, true] {
                m.register_channel(contract(name, num), Capability::Allowed, "value".into())?;
            }
            let raw =
                fs::read_to_string(source.join(format!("packets/{name}.jsonl"))).map_err(err)?;
            if raw.lines().count() != count * 6 {
                return Err("missing or extra frame".into());
            }
            let mut gate = Value::Null;
            for (n, line) in raw.lines().enumerate() {
                let (i, p) = (n / 6, n % 6);
                let Packet { frame, oracle } = serde_json::from_str(line).map_err(err)?;
                let object = slot(fresh, holdout, name, i, p);
                if frame.object != object
                    || frame.stream != object
                    || frame.version != 1
                    || frame.epoch != 1
                    || frame.readings.keys().any(|k| k != "value")
                    || (p != 4
                        && (!matches!(oracle, 0 | 1)
                            || frame.readings.values().any(|v| !matches!(v, 0 | 1))))
                {
                    return Err(format!("invalid frame {object}"));
                }
                // Verify the shared state at ingestion. Only the paid
                // receipt is exposed to the decision callback.
                let factor_wide = if fresh && name == "brain" {
                    let input = &frame.input;
                    let g = &input["gate"];
                    if p == 0 {
                        gate = g.clone();
                    }
                    if g != &gate
                        || g["version"] != "brain/prior-budget/1"
                        || g["prefix"] != input["prefix"]
                        || g["prefix"].as_str().is_none_or(|s| s.len() != 64)
                        || !matches!(g["numeric"].as_u64(), Some(0 | 1))
                        || (g["numeric"] == 0 && !frame.readings.is_empty())
                    {
                        return Err("invalid or changing budget precondition".into());
                    }
                    g["numeric"] == 0
                } else {
                    false
                };
                let spec = contract(name, p == 4);
                let k = m.publish_frame(spec.schema, frame)?;
                let request = Request {
                    instrument: spec.key,
                    parameter: 0,
                    parents: vec![],
                };
                let rid = m.observe(&k, request.clone())?;
                let r = m.receipt(rid).ok_or("missing receipt")?;
                if r.cost != 1 {
                    return Err("unpaid reading".into());
                }
                let proof = r.proof.clone();
                let raw_value = r.reading.as_ref().ok().map(|x| x.value);
                let reference = Reference {
                    source: key(&format!("external-{name}")),
                    request,
                    origin: r.origin.clone(),
                    output: spec.output,
                    interval: [oracle, oracle],
                };
                let conflict = raw_value.is_some() && !m.challenge(rid, reference)?;
                let value = raw_value.filter(|_| !conflict);
                if value.is_some() && !m.verify(rid, 1) {
                    return Err("unauditable measurement".into());
                }
                records.insert(
                    object,
                    Reading {
                        proof,
                        value,
                        conflict,
                        factor_wide,
                        packet: serde_json::from_str(line).map_err(err)?,
                    },
                );
            }
        }
        if m.remaining().0 != 0 || records.len() != size {
            return Err("incomplete metrology".into());
        }
        let monitor = m.view();
        let digest = hash(&serde_json::to_vec(&monitor).map_err(err)?);
        Ok(Self {
            holdout,
            fresh,
            grid,
            records,
            monitor,
            digest,
        })
    }
    pub fn get(&self, domain: &str, i: usize, p: usize) -> &Reading {
        &self.records[&self.address(domain, i, p)]
    }

    // Optional, explicit paths to the trusted native examples. Outside CI
    // these run on demand after the solver commits to each purchase.
    pub fn read(&self, domain: &str, i: usize, p: usize) -> Result<&Reading, String> {
        let r = self.get(domain, i, p);
        if let Some(dir) = std::env::var_os(if self.fresh {
            "THIS_FRESH_DRIVERS"
        } else if self.holdout {
            "THIS_HOLDOUT_DRIVERS"
        } else {
            "THIS_PEER_DRIVERS"
        }) {
            let output = std::process::Command::new(Path::new(&dir).join(domain))
                .args(
                    self.holdout
                        .then_some(if self.fresh { "--fresh" } else { "--holdout" }),
                )
                .args([i.to_string(), p.to_string()])
                .output()
                .map_err(err)?;
            if !output.status.success()
                || serde_json::from_slice::<Value>(&output.stdout).map_err(err)? != r.packet
            {
                return Err(format!("producer drift {domain}/{i}/{p}"));
            }
        }
        Ok(r)
    }
}
