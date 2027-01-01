//! Cross-engine protocol host. All choices, projections and qualifications
//! belong to Journal. This binary authenticates sensor input and scores runs.
mod ablation;
mod allocation;
mod analysis;
mod bank;
mod boundary;
mod fresh;
mod reserved;
use bank::{Bank, Grid};
use serde::Deserialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{collections::BTreeMap, fs, path::Path};
use this_inert_generator::descent::research::{
    Experiment, Factor, Journal, Policy, Sample, Scope, Study, TransferCredit,
};
use this_meta_rhizome::obrain::Archive;
const NAMES: [&str; 3] = ["brain", "3d", "game"];
const SLICE: u64 = 1_000_000;
fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}
fn hash(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|x| format!("{x:02x}"))
        .collect()
}

#[derive(Clone)]
struct Trial {
    arm: &'static str,
    case: usize,
    reverse: bool,
    domains: Vec<&'static str>,
}

impl Trial {
    fn target(arm: &'static str, case: usize, reverse: bool) -> Self {
        Self::rotated(arm, case, case % 3, reverse)
    }
    fn rotated(arm: &'static str, case: usize, rotation: usize, reverse: bool) -> Self {
        let mut domains = NAMES.to_vec();
        domains.rotate_left(rotation);
        if reverse {
            domains.reverse();
        }
        Self {
            arm,
            case,
            reverse,
            domains,
        }
    }
    fn donors() -> impl Iterator<Item = Self> {
        NAMES.into_iter().flat_map(|d| {
            (0..6).map(move |case| Self {
                arm: "donor",
                case,
                reverse: case % 2 != 0,
                domains: vec![d],
            })
        })
    }
    fn slug(&self) -> String {
        format!(
            "{}-{}-{}-{}",
            self.arm,
            self.case,
            usize::from(self.reverse),
            self.domains.join("-")
        )
    }
    fn cut(&self, probe: usize) -> usize {
        let ordinal = probe / self.domains.len();
        if self.reverse { 3 - ordinal } else { ordinal }
    }
    fn probe(&self, index: usize) -> (&'static str, usize) {
        (self.domains[index % self.domains.len()], self.cut(index))
    }
    fn study(&self, b: &Bank) -> Study {
        self.design(
            format!(
                "{}/{}/{}",
                if b.fresh {
                    "fresh/1"
                } else if b.holdout {
                    "allocation/1"
                } else {
                    "peer/1"
                },
                self.slug(),
                b.digest
            ),
            |name, k| b.address(name, self.case, k),
        )
    }

    fn design(&self, objective: String, address: impl Fn(&str, usize) -> String) -> Study {
        let factors: Vec<_> = self
            .domains
            .iter()
            .map(|&name| Factor {
                id: name.to_string(),
                scope: Scope::Parameter,
                models: (0..5).map(|k| format!("crossings-{k}")).collect(),
            })
            .collect();
        let pool = (0..4 * factors.len())
            .map(|pos| {
                let (name, k) = self.probe(pos);
                Experiment {
                    factor: pos % factors.len(),
                    context: address(name, k),
                    predictions: (0..5).map(|m| u8::from(m > k).to_string()).collect(),
                    cost: 1,
                }
            })
            .collect();
        let units = match self.arm {
            "donor" => 3,
            "safe7" | "matched7" | "local7" => 7,
            "safe8" | "matched8" | "local8" => 8,
            _ => 6,
        };
        Study {
            objective,
            revision: 1,
            factors,
            pool,
            policy: match self.arm {
                "fixed" => Policy::Fixed,
                "order" => Policy::InOrder,
                _ => Policy::Adaptive,
            },
            grafts: vec![],
            lambda: 1,
            units,
            steps: u64::from(units) * 2 * SLICE,
            slice: SLICE,
        }
    }

    fn search(
        &self,
        b: &Bank,
        j: &mut Journal,
        c: Option<&TransferCredit<'_>>,
        limit: usize,
    ) -> Result<Vec<usize>, String> {
        let mut calls = vec![];
        while j.purchases().count() < limit {
            if self.arm == "donor" && j.live(0).is_some_and(|v| v.len() <= 1) {
                break;
            }
            let mut failed = None;
            let mut buy = |index| {
                let (name, p) = self.probe(index);
                calls.push(index);
                match b.read(name, self.case, p) {
                    Ok(r) => r.sample().map_err(|s| (s, r.factor_wide)),
                    Err(e) => {
                        failed = Some(e);
                        Err((String::new(), false))
                    }
                }
            };
            let taken = if self.scoped() {
                use this_inert_generator::descent::research::Refusal;
                j.step_scoped(c, |i| {
                    let result = buy(i);
                    result.map_err(|(proof, wide)| {
                        if wide {
                            Refusal::Factor(proof)
                        } else {
                            Refusal::Probe(proof)
                        }
                    })
                })
            } else {
                j.step_observed(c, |i| buy(i).map_err(|(s, _)| s))
            };
            if let Some(e) = failed {
                return Err(e);
            }
            if taken?.is_none() {
                break;
            }
        }
        self.verify_prefix(b, j)?;
        Ok(calls)
    }

    fn scoped(&self) -> bool {
        matches!(self.arm, "scoped" | "informed" | "dual")
    }
    fn verify_prefix(&self, b: &Bank, j: &Journal) -> Result<(), String> {
        let s = self.study(b);
        let mut used = std::collections::BTreeSet::new();
        for x in j.purchases() {
            let (name, p) = self.probe(x.probe);
            let r = b.get(name, self.case, p);
            if !used.insert(x.probe)
                || r.proof != x.source
                || x.factor_wide != (self.scoped() && r.factor_wide)
                || r.value.map(|n| n.to_string()).as_deref() != x.value
            {
                return Err("unbound or repeated purchase".into());
            }
        }
        let spent = used.len() as u32;
        if j.remaining() != (s.units - spent, s.steps - 2 * SLICE * u64::from(spent)) {
            return Err("unexpected budget".into());
        }
        Ok(())
    }

    // Freeze all answers before any reserved request. The scalar review
    // checks a class. A further threshold inside the class can remain open.
    fn finish(&self, b: &Bank, j: &mut Journal) -> Result<Value, String> {
        self.verify_prefix(b, j)?;
        let commitments: Vec<_> = self
            .domains
            .iter()
            .enumerate()
            .map(|(f, &name)| {
                let live = j.live(f).unwrap();
                let class = match live {
                    [k] => Some(*k),
                    _ => None,
                };
                (
                    class,
                    forecast(&b.grid[name][b.index(name, self.case)], live),
                )
            })
            .collect();
        let mut outcomes = BTreeMap::new();
        let mut plan = vec![];
        let (mut steps, mut checks) = (0, 0);
        for x in j.purchases() {
            let (name, p) = self.probe(x.probe);
            plan.push(format!("{name}/{p}"));
            steps += x.steps;
            checks += x.checks;
        }
        for (f, &name) in self.domains.iter().enumerate() {
            let (class, prediction) = commitments[f];
            let mut search = 0;
            let (mut st, mut ch, mut conflicts, mut refusals) = (0, 0, 0, 0);
            for x in j.purchases() {
                let (domain, p) = self.probe(x.probe);
                if domain == name {
                    let r = b.get(name, self.case, p);
                    conflicts += usize::from(r.conflict);
                    refusals += usize::from(r.value.is_none() && !r.conflict);
                    search += 1;
                    st += x.steps;
                    ch += x.checks;
                }
            }
            let number = b.read(name, self.case, 4)?;
            let novel = b.read(name, self.case, 5)?;
            for r in [number, novel] {
                conflicts += usize::from(r.conflict);
                refusals += usize::from(r.value.is_none() && !r.conflict);
            }
            let truth = number.value.map(|n| {
                b.grid[name][b.index(name, self.case)]
                    .cuts
                    .partition_point(|&cut| cut <= n)
            });
            if let (Some(_), Some(k), 0) = (class, truth, conflicts) {
                j.review(
                    Experiment {
                        factor: f,
                        context: b.address(name, self.case, 4),
                        predictions: (0..5).map(|k| k.to_string()).collect(),
                        cost: 1,
                    },
                    Sample {
                        source: number.proof.clone(),
                        value: k.to_string(),
                    },
                )?;
            }
            let qualified = j.qualified(f).is_some();
            if qualified && (truth.is_none() || truth != class) {
                return Err("unbound qualification".into());
            }
            outcomes.insert(
                name,
                json!({"class":class,"truth":truth,"qualified":qualified,
       "forecast":prediction,"observed":novel.value,"verification":[number.proof,novel.proof],
       "live":j.live(f),"conflicts":conflicts,"refusals":refusals,
       "steps":st,"checks":ch,"search":search}),
            );
        }
        let spent = plan.len() + 2 * self.domains.len();
        let log = j.checkpoint()?;
        Ok(
            json!({"arm":self.arm,"case":self.case,"reverse":self.reverse,"plan":plan,"outcomes":outcomes,
      "spent":spent,"remaining":j.remaining(),"steps":steps,"checks":checks,"journal":hash(&log)}),
        )
    }
}

fn forecast(g: &Grid, live: &[usize]) -> Option<u8> {
    let lo = *live.first()?;
    let hi = *live.last()?;
    if lo > 0 && g.cuts[lo - 1] >= g.novel {
        Some(1)
    } else if hi < 4 && g.cuts[hi] <= g.novel {
        Some(0)
    } else {
        None
    }
}

fn archive(
    root: &Path,
    t: &Trial,
    study: Study,
    j: &Journal,
    c: Option<&TransferCredit<'_>>,
    training: bool,
) -> Result<(), String> {
    let bytes = j.checkpoint()?;
    fs::write(root.join("logs").join(t.slug() + ".json"), &bytes).map_err(err)?;
    if c.is_some() || t.arm == "donor" || training {
        let path = root.join("obrain").join(t.slug());
        let mut a = Archive::create(&path)?;
        if let Some(credit) = c {
            a.append_with_credit(0, &bytes, credit)?;
        } else {
            a.append(0, &bytes)?;
        }
        drop(a);
        let a = Archive::open(path)?;
        let (v, restored) = match c {
            Some(credit) => a.resume_with_credit(study, credit)?,
            None => a.resume(study)?,
        };
        if v != 1
            || a.reopen(1)? != bytes
            || restored.checkpoint()? != bytes
            || restored.remaining() != j.remaining()
        {
            return Err("archive mismatch".into());
        }
    } else if Journal::restore(study, &bytes)?.checkpoint()? != bytes {
        return Err("cold audit mismatch".into());
    }
    Ok(())
}

// Rebuild from current OBrain tips. Never accept weights, missing donors,
// historical copies after a withdrawal or a changed set on resume.
fn sources(root: &Path, b: &Bank, omit: Option<&str>) -> Result<Vec<Journal>, String> {
    let mut out = vec![];
    for d in Trial::donors() {
        let a = Archive::open(root.join("obrain").join(d.slug()))?;
        let (v, j) = a.resume(d.study(b))?;
        d.verify_prefix(b, &j)?;
        if v != 1 || j.checkpoint()? != a.reopen(v)? {
            return Err(format!("changed donor {}", d.slug()));
        }
        if j.qualified(0).is_some() {
            let name = d.domains[0];
            let review = b.get(name, d.case, 4);
            let expected = review
                .value
                .map(|n| b.grid[name][d.case].cuts.partition_point(|&v| v <= n));
            let log: Value = serde_json::from_slice(&j.checkpoint()?).map_err(err)?;
            let event = &log["events"][j.qualified(0).unwrap()]["Review"];
            if expected.is_none()
                || j.live(0) != Some(expected.as_slice())
                || event["sample"]["source"] != review.proof
                || event["test"]["context"] != b.address(name, d.case, 4)
                || event["sample"]["value"]
                    .as_str()
                    .and_then(|v| v.parse::<usize>().ok())
                    != expected
                || j.purchases().any(|r| r.value.is_none())
            {
                return Err("unbound source evidence".into());
            }
            if omit != Some(name) {
                out.push(j);
            }
        }
    }
    Ok(out)
}

fn save(path: &Path, v: &Value) -> Result<(), String> {
    fs::write(path, serde_json::to_vec_pretty(v).map_err(err)?).map_err(err)
}

fn run(root: &Path, b: &Bank) -> Result<(), String> {
    fs::create_dir(root).map_err(err)?;
    for sub in ["logs", "obrain"] {
        fs::create_dir(root.join(sub)).map_err(err)?;
    }
    save(&root.join("monitor.json"), &b.monitor)?;
    let mut rows = vec![];
    for t in Trial::donors() {
        let s = t.study(b);
        let mut j = Journal::new(s.clone())?;
        t.search(b, &mut j, None, 3)?;
        rows.push(t.finish(b, &mut j)?);
        archive(root, &t, s, &j, None, false)?;
    }
    let donors = sources(root, b, None)?;
    let c = TransferCredit::from_peer_domains(&donors.iter().collect::<Vec<_>>())?;
    for case in 6..18 {
        for reverse in [false, true] {
            for arm in ["order", "fixed", "local", "peers"] {
                let credit = (arm == "peers").then_some(&c);
                let t = Trial::target(arm, case, reverse);
                let s = t.study(b);
                let mut j = Journal::new(s.clone())?;
                t.search(b, &mut j, credit, 6)?;
                rows.push(t.finish(b, &mut j)?);
                archive(root, &t, s, &j, credit, false)?;
            }
        }
        eprintln!("checked triplet {}", case - 5);
    }
    let after = sources(root, b, None)?;
    if after.len() != donors.len() {
        return Err("donor count changed".into());
    }
    for (before, reopened) in donors.iter().zip(after) {
        if before.checkpoint()? != reopened.checkpoint()? {
            return Err("donor drift".into());
        }
    }
    let mut summary = analysis::summarize(&rows)?;
    summary["admitted"] = json!(donors.len());
    summary["monitor"] = json!(b.digest);
    save(&root.join("summary.json"), &summary)?;
    let lines = rows.iter().map(|r| format!("{r}\n")).collect::<String>();
    fs::write(root.join("runs.jsonl"), lines).map_err(err)?;
    Ok(())
}

fn checkpoint(root: &Path, b: &Bank, resume: bool) -> Result<(), String> {
    let donors = sources(root, b, None)?;
    let refs = donors.iter().collect::<Vec<_>>();
    let c = TransferCredit::from_peer_domains(&refs)?;
    let t = Trial::target("peers", 6, false);
    interrupt(root, b, resume, t, &c, &refs)
}

fn interrupt(
    root: &Path,
    b: &Bank,
    resume: bool,
    t: Trial,
    c: &TransferCredit<'_>,
    refs: &[&Journal],
) -> Result<(), String> {
    use std::io::Write;
    let s = t.study(b);
    let suffix = if b.holdout && t.case > 0 {
        format!("-{}", t.case)
    } else {
        String::new()
    };
    let path = root.join(format!("interrupted{suffix}"));
    if !resume {
        let mut j = Journal::new(s)?;
        let calls = t.search(b, &mut j, Some(c), 3)?;
        if calls.len() != 3 {
            return Err("not an interrupted search".into());
        }
        let mut db = Archive::create(path)?;
        db.append_with_credit(0, &j.checkpoint()?, c)?;
        drop(db);
        println!("DURABLE");
        std::io::stdout().flush().map_err(err)?;
        loop {
            std::thread::park();
        }
    }
    let mut db = Archive::open(&path)?;
    let (version, mut j) = db.resume_with_credit(s.clone(), c)?;
    if version != 1 || j.purchases().count() != 3 || j.remaining() != (3, 6 * SLICE) {
        return Err("unexpected recovery tip".into());
    }
    t.verify_prefix(b, &j)?;
    let before = j.purchases().map(|r| r.probe).collect::<Vec<_>>();
    let prefix = db.reopen(1)?;
    if prefix != j.checkpoint()? || Journal::restore(s.clone(), &prefix).is_ok() {
        return Err("detached prefix".into());
    }
    let mut other = refs.to_vec();
    other.reverse();
    let substituted = TransferCredit::from_peer_domains(&other)?;
    if db.resume_with_credit(s.clone(), &substituted).is_ok() {
        return Err("substitution accepted".into());
    }
    let after = t.search(b, &mut j, Some(c), 6)?;
    if after.len() != 3 || after.iter().any(|p| before.contains(p)) {
        return Err("duplicate or missing purchase".into());
    }
    let outcome = t.finish(b, &mut j)?;
    let result = j.checkpoint()?;
    db.append_with_credit(version, &result, c)?;
    drop(db);
    let db = Archive::open(path)?;
    let (tip, cold) = db.resume_with_credit(s, c)?;
    // The uninterrupted witness is opened only AFTER the second commit.
    // No JSON log, cached decision or score is used to resume the writer.
    let control = Archive::open(root.join("obrain").join(t.slug()))?;
    let expected = control.reopen(control.head_revision()?)?;
    if tip != 2
        || db.reopen(1)? != prefix
        || db.reopen(2)? != expected
        || result != expected
        || cold.checkpoint()? != expected
        || cold.remaining() != j.remaining()
    {
        return Err("divergent interrupted run".into());
    }
    save(
        &root.join(format!("recovery{suffix}.json")),
        &json!({"trial":t.slug(),"before":before,"after":after,"prefix":hash(&prefix),
   "head":hash(&result),"remaining":j.remaining(),"prefix_remaining":[3,6*SLICE],
   "durable_revisions":tip,"bytes":result.len(),"outcome":outcome,"sources":refs.len()}),
    )
}

fn main() -> Result<(), String> {
    let args = std::env::args().skip(1).collect::<Vec<_>>();
    let [action, path] = args.as_slice() else {
        return Err("expected action and path".into());
    };
    let root = Path::new(path);
    let b = Bank::load()?;
    if let Some(command) = action.strip_prefix("allocation-") {
        return allocation::command(command, root, &b);
    }
    match action.as_str() {
        "run" => run(root, &b),
        "ablation" => ablation::run(root, &b),
        "pause" => checkpoint(root, &b, false),
        "resume" => checkpoint(root, &b, true),
        _ => Err("unknown mode".into()),
    }
}

#[test]
fn inner_cut_and_outer_bounds() {
    let grid = Grid {
        cuts: [20, 40, 80, 160],
        novel: 60,
    };
    assert_eq!(forecast(&grid, &[2]), None);
    assert_eq!(forecast(&grid, &[1, 2]), None);
    assert_eq!(forecast(&grid, &[0, 1]), Some(0));
    assert_eq!(forecast(&grid, &[3, 4]), Some(1));
    assert_eq!(forecast(&grid, &[]), None);
}
