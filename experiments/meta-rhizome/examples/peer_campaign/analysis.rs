//! Offline evaluation of the frozen peer protocol. Only completed trace rows
//! enter here. No observations, budgets or choices flow back to the solver.
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

const ENGINES: [&str; 3] = ["brain", "3d", "game"];
const ARMS: [&str; 4] = ["order", "fixed", "local", "peers"];

#[derive(Deserialize)]
struct Row {
    arm: String,
    case: u8,
    reverse: bool,
    steps: u64,
    checks: u64,
    spent: u32,
    plan: Vec<String>,
    outcomes: BTreeMap<String, Outcome>,
}

#[derive(Deserialize)]
struct Outcome {
    search: u32,
    steps: u64,
    checks: u64,
    qualified: bool,
    // The four keys must be present. Null explicitly records missing data.
    #[serde(deserialize_with = "Option::deserialize")]
    class: Option<u8>,
    #[serde(deserialize_with = "Option::deserialize")]
    truth: Option<u8>,
    #[serde(deserialize_with = "Option::deserialize")]
    forecast: Option<u8>,
    #[serde(deserialize_with = "Option::deserialize")]
    observed: Option<u8>,
    conflicts: u32,
}

impl Row {
    fn validate(&self) -> Result<(), String> {
        let donor = self.arm == "donor";
        let valid = if donor {
            self.case < 6 && self.outcomes.len() == 1
        } else {
            ARMS.contains(&self.arm.as_str())
                && (6..18).contains(&self.case)
                && self.outcomes.len() == 3
        };
        if !valid {
            return Err("invalid case, arm or factor count".into());
        }
        let limit = if donor { 3 } else { 6 };
        let mut probes = BTreeSet::new();
        if self.plan.len() > limit
            || self.plan.iter().any(|probe| {
                !probes.insert(probe)
                    || !probe.split_once('/').is_some_and(|(engine, cut)| {
                        self.outcomes.contains_key(engine) && matches!(cut, "0" | "1" | "2" | "3")
                    })
            })
        {
            return Err("invalid acquisition plan".into());
        }
        let mut steps = 0;
        let mut checks = 0;
        for (engine, outcome) in &self.outcomes {
            if !ENGINES.contains(&engine.as_str())
                || outcome
                    .class
                    .into_iter()
                    .chain(outcome.truth)
                    .any(|x| x > 4)
                || outcome
                    .forecast
                    .into_iter()
                    .chain(outcome.observed)
                    .any(|x| x > 1)
                || self.probes(engine).count() != outcome.search as usize
                || outcome.steps.max(outcome.checks) > 2_000_000 * u64::from(outcome.search)
            {
                return Err(format!("invalid outcome or work for {engine}"));
            }
            steps += outcome.steps;
            checks += outcome.checks;
        }
        if self.spent as usize != self.plan.len() + 2 * self.outcomes.len()
            || self.steps != steps
            || self.checks != checks
        {
            return Err("inconsistent acquisition, audit or solver costs".into());
        }
        Ok(())
    }

    fn probes<'a>(&'a self, engine: &'a str) -> impl Iterator<Item = &'a str> {
        self.plan.iter().filter_map(move |p| {
            let (name, cut) = p.split_once('/')?;
            (name == engine).then_some(cut)
        })
    }
}

#[derive(Default, Serialize)]
struct Scores {
    valid: u32,
    errors: u32,
    abstentions: u32,
    unavailable: u32,
    unqualified: u32,
}

impl Scores {
    fn add(&mut self, guess: Option<u8>, actual: Option<u8>, qualified: bool) {
        match (guess, actual) {
            (_, None) => self.unavailable += 1,
            (None, _) => self.abstentions += 1,
            (Some(x), Some(y)) if x != y => self.errors += 1,
            _ if !qualified => self.unqualified += 1,
            _ => self.valid += 1,
        }
    }
}

#[derive(Default)]
struct Totals {
    factors: u32,
    search: u32,
    steps: u64,
    checks: u64,
    conflicts: u64,
    class: Scores,
    novel: Scores,
}

impl Totals {
    fn add(&mut self, o: &Outcome) {
        self.factors += 1;
        self.search += o.search;
        self.steps += o.steps;
        self.checks += o.checks;
        self.conflicts += u64::from(o.conflicts);
        self.class.add(o.class, o.truth, o.qualified);
        self.novel.add(o.forecast, o.observed, true);
    }

    fn report(self) -> Value {
        let audits = 2 * self.factors;
        let spent = self.search + audits;
        let n = self.class.valid;
        json!({
            "factors": self.factors, "search": self.search, "audits": audits, "spent": spent,
            "steps": self.steps, "checks": self.checks, "conflicts": self.conflicts,
            "class": self.class, "novel": self.novel,
            "search_per_validation": (n > 0).then_some([self.search,n]),
            "spent_per_validation": (n > 0).then_some([spent,n])
        })
    }
}

#[derive(Default)]
struct Delta {
    gains: Vec<(u8, bool)>,
    losses: Vec<(u8, bool)>,
}

impl Delta {
    fn add(&mut self, key: (u8, bool), local: bool, peers: bool) {
        match (local, peers) {
            (false, true) => self.gains.push(key),
            (true, false) => self.losses.push(key),
            _ => {}
        }
    }

    fn report(self) -> Value {
        json!({"gains":self.gains.len(), "losses":self.losses.len(),
            "gained_cases":self.gains,"lost_cases":self.losses})
    }
}

#[derive(Default)]
struct Comparison {
    changed_plans: usize,
    class: Delta,
    novel: Delta,
}

/// One donor per engine and index. Exactly four arms for both orders of each
/// target. The two orders are repeated measurements, not independent samples.
pub fn summarize(rows: &[Value]) -> Result<Value, String> {
    if rows.len() != 18 + 96 {
        return Err("expected 18 donor and 96 target traces".into());
    }
    let mut donors = BTreeSet::new();
    let mut targets = BTreeMap::new();
    let mut arms = BTreeMap::<String, Totals>::new();
    let mut engines = BTreeMap::<String, BTreeMap<String, Totals>>::new();
    for (i, row) in rows.iter().enumerate() {
        let r = Row::deserialize(row).map_err(|e| format!("row {i}: {e}"))?;
        r.validate().map_err(|e| format!("row {i}: {e}"))?;
        for (name, outcome) in &r.outcomes {
            if r.arm == "donor" && !donors.insert((r.case, name.clone())) {
                return Err("duplicate donor".into());
            }
            arms.entry(r.arm.clone()).or_default().add(outcome);
            engines
                .entry(name.clone())
                .or_default()
                .entry(r.arm.clone())
                .or_default()
                .add(outcome);
        }
        if r.arm != "donor"
            && targets
                .insert((r.case, r.reverse, r.arm.clone()), r)
                .is_some()
        {
            return Err("duplicate target".into());
        }
    }
    let mut total = Comparison::default();
    let mut paired = BTreeMap::<&str, Comparison>::new();
    for case in 6..18 {
        for reverse in [false, true] {
            let get = |arm: &str| {
                targets
                    .get(&(case, reverse, arm.to_owned()))
                    .ok_or_else(|| format!("missing {arm}/{case}/{reverse}"))
            };
            let local = get("local")?;
            let peers = get("peers")?;
            total.changed_plans += usize::from(local.plan != peers.plan);
            for name in ENGINES {
                let a = &local.outcomes[name];
                let b = &peers.outcomes[name];
                for arm in ARMS {
                    let o = &get(arm)?.outcomes[name];
                    if (o.truth, o.observed) != (a.truth, a.observed) {
                        return Err(format!("different audit for {name}/{case}/{reverse}"));
                    }
                }
                let cmp = paired.entry(name).or_default();
                cmp.changed_plans += usize::from(local.probes(name).ne(peers.probes(name)));
                let valid = |o: &Outcome| o.qualified && o.class.is_some() && o.class == o.truth;
                let correct = |o: &Outcome| o.forecast.is_some() && o.forecast == o.observed;
                for c in [cmp, &mut total] {
                    c.class.add((case, reverse), valid(a), valid(b));
                    c.novel.add((case, reverse), correct(a), correct(b));
                }
            }
        }
    }
    let report = |m: BTreeMap<String, Totals>| {
        m.into_iter()
            .map(|(arm, total)| (arm, total.report()))
            .collect::<BTreeMap<_, _>>()
    };
    let by_engine = engines
        .into_iter()
        .map(|(k, m)| (k, report(m)))
        .collect::<BTreeMap<_, _>>();
    let detail = paired
        .into_iter()
        .map(|(name, cmp)| {
            let result = json!({
                "changed_plans":cmp.changed_plans,
                "class":cmp.class.report(),
                "novel":cmp.novel.report()
            });
            (name, result)
        })
        .collect::<BTreeMap<_, _>>();
    Ok(json!({
        "arms":report(arms), "engines":by_engine,
        "paired":{"plans":24, "changed_plans":total.changed_plans, "engines":detail,
            "class":{"gains":total.class.gains.len(),"losses":total.class.losses.len()},
            "novel":{"gains":total.novel.gains.len(),"losses":total.novel.losses.len()}}
    }))
}
