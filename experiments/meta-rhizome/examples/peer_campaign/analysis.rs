//! Offline evaluation of the frozen peer protocol. Only completed trace rows
//! enter here. No observations, budgets or choices flow back to the solver.
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

const ENGINES: [&str; 3] = ["brain", "3d", "game"];
const ARMS: [&str; 4] = ["order", "fixed", "local", "peers"];
const HOLDOUT_ARMS: [&str; 6] = ["order", "fixed", "local", "peers", "allocation", "learned"];

#[derive(Clone, Copy, PartialEq, Eq)]
enum Protocol {
    Original,
    Holdout,
}

impl Protocol {
    fn cases(self) -> std::ops::Range<u8> {
        match self {
            Self::Original => 6..18,
            Self::Holdout => 0..24,
        }
    }

    fn arms(self) -> &'static [&'static str] {
        match self {
            Self::Original => &ARMS,
            Self::Holdout => &HOLDOUT_ARMS,
        }
    }
}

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
    fn validate(&self, protocol: Protocol) -> Result<(), String> {
        let donor = self.arm == "donor";
        let valid = if donor {
            protocol == Protocol::Original && self.case < 6 && self.outcomes.len() == 1
        } else {
            protocol.arms().contains(&self.arm.as_str())
                && protocol.cases().contains(&self.case)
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

// These fields are mandatory only for the new protocol. A digest identifies
// a receipt. The host still has to verify it against the native measurements.
#[derive(Deserialize)]
struct Evidence {
    live: Vec<u8>,
    verification: [String; 2],
    refusals: u32,
}

fn digest(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|c| c.is_ascii_hexdigit())
}

impl Evidence {
    fn validate(&self, o: &Outcome) -> Result<(), String> {
        let isolated = match self.live.as_slice() {
            [k] => Some(*k),
            _ => None,
        };
        let missing = u32::from(o.observed.is_none()) + u32::from(o.truth.is_none());
        let unavailable = self
            .refusals
            .checked_add(o.conflicts)
            .ok_or("count overflow")?;
        if !self.verification.iter().all(|p| digest(p))
            || self.verification[0] == self.verification[1]
            || self.live.iter().any(|&x| x > 4)
            || self.live.windows(2).any(|p| p[0] >= p[1])
            || o.class != isolated
            || (o.qualified && (o.class.is_none() || o.class != o.truth || o.conflicts != 0))
            || !(missing..=missing + o.search).contains(&unavailable)
            || (unavailable == missing + o.search && self.live.len() != 5)
        {
            return Err("inconsistent evidence, refusals or qualification".into());
        }
        Ok(())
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
    refusals: u64,
    class: Scores,
    novel: Scores,
}

impl Totals {
    fn add(&mut self, o: &Outcome, refusals: u32) {
        self.factors += 1;
        self.search += o.search;
        self.steps += o.steps;
        self.checks += o.checks;
        self.conflicts += u64::from(o.conflicts);
        self.refusals += u64::from(refusals);
        self.class.add(o.class, o.truth, o.qualified);
        self.novel.add(o.forecast, o.observed, true);
    }

    fn report(self, protocol: Protocol) -> Value {
        let audits = 2 * self.factors;
        let spent = self.search + audits;
        let n = self.class.valid;
        let mut report = json!({
            "factors": self.factors, "search": self.search, "audits": audits, "spent": spent,
            "steps": self.steps, "checks": self.checks, "conflicts": self.conflicts,
            "class": self.class, "novel": self.novel,
            "search_per_validation": (n > 0).then_some([self.search,n]),
            "spent_per_validation": (n > 0).then_some([spent,n])
        });
        if protocol == Protocol::Holdout {
            report["refusals"] = json!(self.refusals);
        }
        report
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

#[derive(Default)]
struct Matched {
    total: Comparison,
    engines: BTreeMap<&'static str, Comparison>,
    new_conflicts: BTreeMap<&'static str, Vec<(u8, bool)>>,
}

impl Matched {
    fn report(self, protocol: Protocol) -> Value {
        let detail = self
            .engines
            .into_iter()
            .map(|(name, cmp)| {
                let mut result = json!({
                    "changed_plans":cmp.changed_plans,
                    "class":cmp.class.report(),
                    "novel":cmp.novel.report()
                });
                if protocol == Protocol::Holdout {
                    let conflicts = self.new_conflicts.get(name).map_or(&[][..], Vec::as_slice);
                    result["new_conflict_cases"] = json!(conflicts);
                }
                (name, result)
            })
            .collect::<BTreeMap<_, _>>();
        let total = self.total;
        json!({"plans":protocol.cases().len()*2, "changed_plans":total.changed_plans, "engines":detail,
            "class":{"gains":total.class.gains.len(),"losses":total.class.losses.len()},
            "novel":{"gains":total.novel.gains.len(),"losses":total.novel.losses.len()}})
    }
}

type Arms = BTreeMap<String, Totals>;
struct Evaluation {
    protocol: Protocol,
    arms: Arms,
    engines: BTreeMap<String, Arms>,
    targets: BTreeMap<(u8, bool, String), Row>,
}

impl Evaluation {
    fn read(rows: &[Value], protocol: Protocol) -> Result<Self, String> {
        match protocol {
            Protocol::Original if rows.len() != 18 + 96 => {
                return Err("expected 18 donor and 96 target traces".into());
            }
            Protocol::Holdout if rows.len() != 24 * 2 * 6 => {
                return Err("expected 288 holdout traces".into());
            }
            _ => {}
        }
        let mut donors = BTreeSet::new();
        let mut audits = BTreeMap::new();
        let mut targets = BTreeMap::new();
        let mut arms = Arms::new();
        let mut engines = BTreeMap::<String, Arms>::new();
        for (i, row) in rows.iter().enumerate() {
            let r = Row::deserialize(row).map_err(|e| format!("row {i}: {e}"))?;
            r.validate(protocol).map_err(|e| format!("row {i}: {e}"))?;
            if protocol == Protocol::Holdout {
                let left = 6 - r.plan.len();
                if row["remaining"] != json!([left, 2_000_000 * left])
                    || !row["journal"].as_str().is_some_and(digest)
                {
                    return Err(format!("invalid budget or journal at row {i}"));
                }
            }
            for (name, outcome) in &r.outcomes {
                let mut refusals = 0;
                if r.arm == "donor" {
                    if !donors.insert((r.case, name.clone())) {
                        return Err("duplicate donor".into());
                    }
                } else {
                    let proofs = if protocol == Protocol::Holdout {
                        let evidence = Evidence::deserialize(&row["outcomes"][name])
                            .map_err(|e| format!("row {i}/{name}: {e}"))?;
                        evidence
                            .validate(outcome)
                            .map_err(|e| format!("row {i}/{name}: {e}"))?;
                        refusals = evidence.refusals;
                        Some(evidence.verification)
                    } else {
                        None
                    };
                    // Legacy checks compare arms within one order. The holdout
                    // additionally pins both orderings to the same audit pair.
                    let key = (
                        r.case,
                        protocol == Protocol::Original && r.reverse,
                        name.clone(),
                    );
                    let audit = (outcome.truth, outcome.observed, proofs);
                    if audits.entry(key).or_insert_with(|| audit.clone()) != &audit {
                        return Err(format!(
                            "different audit for {name}/{}/{}",
                            r.case, r.reverse
                        ));
                    }
                }
                arms.entry(r.arm.clone())
                    .or_default()
                    .add(outcome, refusals);
                engines
                    .entry(name.clone())
                    .or_default()
                    .entry(r.arm.clone())
                    .or_default()
                    .add(outcome, refusals);
            }
            if r.arm != "donor"
                && targets
                    .insert((r.case, r.reverse, r.arm.clone()), r)
                    .is_some()
            {
                return Err("duplicate target".into());
            }
        }
        // Every key is in range and unique. Require the entire Cartesian
        // product before indexing any engine, including the two new controls.
        if targets.len() != protocol.cases().len() * 2 * protocol.arms().len() {
            return Err("incomplete campaigns".into());
        }
        Ok(Self {
            protocol,
            arms,
            engines,
            targets,
        })
    }

    fn compare(&self, baseline: &str, candidate: &str) -> Matched {
        let mut matched = Matched::default();
        for case in self.protocol.cases() {
            for reverse in [false, true] {
                let a = &self.targets[&(case, reverse, baseline.to_owned())];
                let b = &self.targets[&(case, reverse, candidate.to_owned())];
                matched.total.changed_plans += usize::from(a.plan != b.plan);
                for name in ENGINES {
                    let left = &a.outcomes[name];
                    let right = &b.outcomes[name];
                    let cmp = matched.engines.entry(name).or_default();
                    cmp.changed_plans += usize::from(a.probes(name).ne(b.probes(name)));
                    let valid =
                        |o: &Outcome| o.qualified && o.class.is_some() && o.class == o.truth;
                    let correct = |o: &Outcome| o.forecast.is_some() && o.forecast == o.observed;
                    for c in [cmp, &mut matched.total] {
                        c.class.add((case, reverse), valid(left), valid(right));
                        c.novel.add((case, reverse), correct(left), correct(right));
                    }
                    if right.conflicts > left.conflicts {
                        matched
                            .new_conflicts
                            .entry(name)
                            .or_default()
                            .push((case, reverse));
                    }
                }
            }
        }
        matched
    }

    fn criterion(&self, versus_local: &Matched) -> Value {
        let mut met = true;
        let mut detail = BTreeMap::new();
        for name in ENGINES {
            let arms = &self.engines[name];
            let local = &arms["local"];
            let learned = &arms["learned"];
            let class = if name == "game" {
                learned.class.valid > local.class.valid
                    && learned.class.valid >= arms["peers"].class.valid
            } else {
                learned.class.valid >= local.class.valid
            };
            let novel = learned.novel.valid >= local.novel.valid;
            let zero_errors = learned.class.errors == 0 && learned.novel.errors == 0;
            let no_new_conflicts = !versus_local.new_conflicts.contains_key(name);
            let pass = class && novel && zero_errors && no_new_conflicts;
            met &= pass;
            detail.insert(
                name,
                json!({"class":class,"novel":novel,"zero_errors":zero_errors,
                "no_new_conflicts":no_new_conflicts,"met":pass}),
            );
        }
        let total = &versus_local.total;
        json!({"met":met, "engines":detail,
            "no_paired_losses_vs_local":total.class.losses.is_empty() && total.novel.losses.is_empty()})
    }

    fn report(self, paired: Value) -> Value {
        let report = |m: Arms| {
            m.into_iter()
                .map(|(arm, total)| (arm, total.report(self.protocol)))
                .collect::<BTreeMap<_, _>>()
        };
        let by_engine = self
            .engines
            .into_iter()
            .map(|(k, m)| (k, report(m)))
            .collect::<BTreeMap<_, _>>();
        json!({"arms":report(self.arms), "engines":by_engine, "paired":paired})
    }
}

/// One donor per engine and index. Exactly four arms for both orders of each
/// target. The two orders are repeated measurements, not independent samples.
pub fn summarize(rows: &[Value]) -> Result<Value, String> {
    let study = Evaluation::read(rows, Protocol::Original)?;
    let paired = study.compare("local", "peers").report(study.protocol);
    Ok(study.report(paired))
}

/// Evaluate every held-out target in both orders. The aggregate criterion
/// and individual regressions are separate findings. Neither promotes a policy.
pub fn holdout(rows: &[Value]) -> Result<Value, String> {
    let study = Evaluation::read(rows, Protocol::Holdout)?;
    let learned = study.compare("local", "learned");
    let criterion = study.criterion(&learned);
    let mut paired = BTreeMap::new();
    paired.insert(
        "learned_vs_local".to_owned(),
        learned.report(study.protocol),
    );
    for (candidate, baseline) in [
        ("peers", "local"),
        ("learned", "peers"),
        ("learned", "allocation"),
        ("allocation", "local"),
    ] {
        paired.insert(
            format!("{candidate}_vs_{baseline}"),
            study.compare(baseline, candidate).report(study.protocol),
        );
    }
    let mut result = study.report(json!(paired));
    result["criterion"] = criterion;
    result["promotion"] = json!(false);
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    // Fabricated records exercise the evaluator independently of either bank.
    // The local arm loses two Game cases and learned loses a different one.
    fn synthetic() -> Vec<Value> {
        let mut rows = vec![];
        for case in 0..24 {
            for reverse in [false, true] {
                for arm in HOLDOUT_ARMS {
                    let mut plan = vec![];
                    let mut outcomes = BTreeMap::new();
                    for (i, engine) in ENGINES.into_iter().enumerate() {
                        let ambiguous = engine == "game"
                            && !reverse
                            && if arm == "learned" {
                                case == 2
                            } else {
                                case < 2
                            };
                        let unavailable = engine == "brain" && case == 5;
                        let proof = case * 6 + 2 * i;
                        plan.push(format!("{engine}/{}", u8::from(ambiguous)));
                        plan.push(format!("{engine}/2"));
                        outcomes.insert(engine,json!({
                            "search":2, "steps":4, "checks":2,
                            "class":(!ambiguous).then_some(0), "truth":0, "qualified":!ambiguous,
                            "live":if ambiguous {vec![0,1]} else {vec![0]},
                            "forecast":0, "observed":(!unavailable).then_some(0),
                            "refusals":u8::from(unavailable), "conflicts":0,
                            "verification":[format!("{proof:064x}"),format!("{:064x}",proof+1)]
                        }));
                    }
                    rows.push(json!({"case":case,"reverse":reverse,"arm":arm,"plan":plan,
                        "outcomes":outcomes,"spent":12,"remaining":[0,0],"steps":12,"checks":6,
                        "journal":format!("{:064x}",rows.len())}));
                }
            }
        }
        rows
    }

    #[test]
    fn aggregate_gain_does_not_hide_a_paired_loss_or_promote() -> Result<(), String> {
        let mut rows = synthetic();
        let report = holdout(&rows)?;
        rows.reverse();
        assert_eq!(report, holdout(&rows)?);
        assert_eq!(report["criterion"]["met"], true);
        assert_eq!(report["criterion"]["no_paired_losses_vs_local"], false);
        assert_eq!(report["promotion"], false);
        assert_eq!(report["engines"]["brain"]["learned"]["refusals"], 2);
        assert_eq!(
            report["engines"]["brain"]["learned"]["novel"]["unavailable"],
            2
        );
        assert_eq!(
            report["arms"]["learned"]["spent_per_validation"],
            json!([576, 143])
        );
        assert_eq!(report["paired"].as_object().unwrap().len(), 5);
        let game = &report["paired"]["learned_vs_local"]["engines"]["game"]["class"];
        assert_eq!(game["gained_cases"], json!([[0, false], [1, false]]));
        assert_eq!(game["lost_cases"], json!([[2, false]]));
        Ok(())
    }

    #[test]
    fn reject_incomplete_duplicate_or_detached_evidence() {
        let mut rows = synthetic();
        assert!(holdout(&rows[1..]).is_err());
        let original = rows[0].clone();
        rows[0] = rows[1].clone();
        assert!(holdout(&rows).is_err());
        for (path, value) in [
            ("/arm", json!("donor")),
            ("/case", json!(24)),
            ("/spent", json!(11)),
            ("/remaining/0", json!(1)),
            ("/plan/0", json!("brain/2")),
            ("/steps", json!(1)),
            ("/checks", json!(1)),
            ("/outcomes/game/qualified", json!(true)),
            ("/outcomes/game/refusals", json!(5)),
            ("/outcomes/game/live", json!([0])),
            ("/journal", json!("unbound")),
        ] {
            rows[0] = original.clone();
            *rows[0].pointer_mut(path).unwrap() = value;
            assert!(holdout(&rows).is_err(), "{path}");
        }
        rows[0] = original;
        // A coherent audit substitution in every arm of just one order.
        for r in rows
            .iter_mut()
            .filter(|r| r["case"] == 0 && r["reverse"] == true)
        {
            r["outcomes"]["brain"]["verification"][0] = json!("f".repeat(64));
        }
        assert!(holdout(&rows).is_err());
    }

    fn direct<'a>(rows: &'a mut [Value], arm: &str, case: u8) -> &'a mut Value {
        rows.iter_mut()
            .find(|r| r["arm"] == arm && r["case"] == case && r["reverse"] == false)
            .unwrap()
    }

    #[test]
    fn every_primary_condition_can_veto_the_gain() -> Result<(), String> {
        let baseline = synthetic();
        for (i, engine) in ENGINES.into_iter().enumerate() {
            // Game ties local, or one of its peers loses a validation.
            let mut rows = baseline.clone();
            let row = direct(&mut rows, "learned", 0);
            row["plan"][2 * i] = json!(format!("{engine}/1"));
            let o = &mut row["outcomes"][engine];
            o["qualified"] = json!(false);
            o["class"] = Value::Null;
            o["live"] = json!([0, 1]);
            assert_eq!(holdout(&rows)?["criterion"]["met"], false);

            let mut rows = baseline.clone();
            direct(&mut rows, "learned", 0)["outcomes"][engine]["forecast"] = Value::Null;
            assert_eq!(holdout(&rows)?["criterion"]["met"], false);
            // Equal valid counts, but learned now commits one error.
            direct(&mut rows, "local", 0)["outcomes"][engine]["forecast"] = Value::Null;
            direct(&mut rows, "learned", 0)["outcomes"][engine]["forecast"] = json!(1);
            let result = holdout(&rows)?;
            assert_eq!(result["criterion"]["engines"][engine]["novel"], true);
            assert_eq!(result["criterion"]["met"], false);
        }
        let mut rows = baseline.clone();
        for case in 0..2 {
            let r = direct(&mut rows, "peers", case);
            r["plan"][4] = json!("game/0");
            let game = &mut r["outcomes"]["game"];
            game["qualified"] = json!(true);
            game["class"] = json!(0);
            game["live"] = json!([0]);
        }
        // Above local but behind peers on Game.
        assert_eq!(holdout(&rows)?["criterion"]["met"], false);
        let mut rows = baseline;
        direct(&mut rows, "learned", 2)["outcomes"]["game"]["conflicts"] = json!(1);
        assert_eq!(holdout(&rows)?["criterion"]["met"], false);
        Ok(())
    }
}
