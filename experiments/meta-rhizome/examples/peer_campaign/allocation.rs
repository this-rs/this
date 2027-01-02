//! Frozen training and held-out comparisons. All decisions stay in Journal.
use super::*;
use this_inert_generator::descent::research::{Challenge, Comparison};

const BASELINE: &str = include_str!("../../peer/runs.jsonl");
const ARMS: [&str; 6] = ["order", "fixed", "local", "peers", "allocation", "learned"];

fn known(t: &Trial, digest: &str) -> Result<(), String> {
    let rows = BASELINE
        .lines()
        .map(|line| serde_json::from_str::<Value>(line).map_err(err));
    for r in rows {
        let r = r?;
        if r["arm"] == t.arm
            && r["case"] == t.case
            && r["reverse"] == t.reverse
            && r["journal"] == digest
            && t.domains.iter().all(|d| r["outcomes"][*d].is_object())
        {
            return Ok(());
        }
    }
    Err(format!("unrecognised historical proof {}", t.slug()))
}

fn dirs(root: &Path) -> Result<(), String> {
    for path in [root.to_owned(), root.join("logs"), root.join("obrain")] {
        fs::create_dir(path).map_err(err)?;
    }
    Ok(())
}

fn train(root: &Path, b: &Bank) -> Result<(), String> {
    dirs(root)?;
    let replay = |t: Trial, c: Option<&TransferCredit<'_>>| -> Result<(), String> {
        let s = t.study(b);
        let mut j = Journal::new(s.clone())?;
        t.search(b, &mut j, c, s.units as usize)?;
        t.finish(b, &mut j)?;
        known(&t, &hash(&j.checkpoint()?))?;
        archive(root, &t, s, &j, c, true)
    };
    for t in Trial::donors() {
        replay(t, None)?;
    }
    let donors = sources(root, b, None)?;
    let raw = TransferCredit::from_peer_domains(&donors.iter().collect::<Vec<_>>())?;
    for case in 6..18 {
        for reverse in [false, true] {
            replay(Trial::target("local", case, reverse), None)?;
            replay(Trial::target("peers", case, reverse), Some(&raw))?;
        }
    }
    Ok(())
}

fn historical(root: &Path, b: &Bank, t: &Trial) -> Result<Archive, String> {
    let a = Archive::open(root.join("obrain").join(t.slug()))?;
    if a.head_revision()? != 1 {
        return Err("changed calibration revision".into());
    }
    known(t, &hash(&a.reopen(1)?))?;
    if b.holdout {
        return Err("targets may never calibrate themselves".into());
    }
    Ok(a)
}

fn pairs(root: &Path, b: &Bank, raw: &TransferCredit<'_>) -> Result<Vec<[Comparison; 2]>, String> {
    let compare = |case, reverse| -> Result<Comparison, String> {
        let l = Trial::target("local", case, reverse);
        let r = Trial::target("peers", case, reverse);
        let (_, local) = historical(root, b, &l)?.resume(l.study(b))?;
        let (_, transferred) = historical(root, b, &r)?.resume_with_credit(r.study(b), raw)?;
        l.verify_prefix(b, &local)?;
        r.verify_prefix(b, &transferred)?;
        let challenges = l
            .domains
            .iter()
            .map(|name| {
                let o = b.get(name, case, 5);
                let grid = &b.grid[name][case];
                Challenge {
                    receipt: o.proof.clone(),
                    observed: o.value.map(|x| x.to_string()),
                    predictions: (0..5)
                        .map(|k| forecast(grid, &[k]).map(|v| v.to_string()))
                        .collect(),
                }
            })
            .collect();
        Ok(Comparison {
            local,
            transferred,
            challenges,
        })
    };
    (6..18)
        .map(|case| Ok([compare(case, false)?, compare(case, true)?]))
        .collect()
}

fn run(
    root: &Path,
    b: &Bank,
    raw: &TransferCredit<'_>,
    allocation: &TransferCredit<'_>,
    learned: &TransferCredit<'_>,
) -> Result<(), String> {
    fs::create_dir(root.join("logs")).map_err(err)?;
    fs::create_dir(root.join("obrain")).map_err(err)?;
    save(&root.join("monitor.json"), &b.monitor)?;
    let mut rows = vec![];
    for i in 0..24 {
        for reverse in [false, true] {
            for arm in ARMS {
                let t = Trial::target(arm, i, reverse);
                let credit = match arm {
                    "allocation" => Some(allocation),
                    "learned" => Some(learned),
                    "peers" => Some(raw),
                    _ => None,
                };
                let s = t.study(b);
                let mut j = Journal::new(s.clone())?;
                t.search(b, &mut j, credit, 6)?;
                rows.push(t.finish(b, &mut j)?);
                if arm == "learned"
                    && (Journal::restore_with_credit(s.clone(), &j.checkpoint()?, allocation)
                        .is_ok()
                        || Journal::restore_with_credit(s.clone(), &j.checkpoint()?, raw).is_ok())
                {
                    return Err("unbound transfer policy".into());
                }
                archive(root, &t, s, &j, credit, false)?;
            }
        }
        eprintln!("checked six policies and both orders on triplet {}", i);
    }
    let mut report = analysis::holdout(&rows)?;
    report["monitor"] = json!(b.digest);
    save(&root.join("summary.json"), &report)?;
    let lines = rows.iter().map(|r| format!("{r}\n")).collect::<String>();
    fs::write(root.join("runs.jsonl"), lines).map_err(err)
}

pub fn command(command: &str, root: &Path, b: &Bank) -> Result<(), String> {
    let previous = root.join("training");
    if command == "fit" {
        fs::create_dir(root).map_err(err)?;
        train(&previous, b)?;
    }
    for t in Trial::donors() {
        historical(&previous, b, &t)?;
    }
    let donors = sources(&previous, b, None)?;
    let refs = donors.iter().collect::<Vec<_>>();
    let raw = TransferCredit::from_peer_domains(&refs)?;
    let panel = pairs(&previous, b, &raw)?;
    let learned = TransferCredit::from_peer_domains(&refs)?.calibrated(&panel, true)?;
    let report = learned.calibration_report().ok_or("missing calibration")?;
    if command == "fit" {
        return save(&root.join("calibration.json"), &report);
    }
    if serde_json::from_slice::<Value>(
        &fs::read(Path::new(env!("CARGO_MANIFEST_DIR")).join("allocation/calibration.json"))
            .map_err(err)?,
    )
    .map_err(err)?
        != report
    {
        return Err("calibration drift".into());
    }
    if command == "protected" {
        return boundary::protected(root, &learned);
    }
    if command == "boundary" {
        let allocation = TransferCredit::from_peer_domains(&refs)?.calibrated(&panel, false)?;
        return boundary::run(root, &allocation, &learned);
    }
    if command == "dual-finite" {
        return boundary::conditional::dual(root, &learned);
    }
    if command == "fresh-finite" {
        return boundary::conditional::run(root, &learned);
    }
    let fresh = command.starts_with("fresh") || command.starts_with("dual");
    let held = if fresh {
        Bank::fresh()?
    } else {
        Bank::panel(true)?
    };
    if NAMES.iter().any(|d| {
        b.grid[d]
            .iter()
            .chain(&held.grid[d])
            .any(|g| g.cuts != b.grid[d][0].cuts)
    }) {
        return Err("changed partition semantics".into());
    }
    if fresh {
        return fresh::run(command, root, &held, &learned);
    }
    if matches!(
        command,
        "reserved" | "reserved-live" | "reserved-pause" | "reserved-resume"
    ) {
        return reserved::run(command, root, &held, &learned);
    }
    if matches!(command, "orders" | "witness") {
        let allocation = TransferCredit::from_peer_domains(&refs)?.calibrated(&panel, false)?;
        return boundary::orders(root, &held, &allocation, &learned, command == "witness");
    }
    // Optional supplementary interruption for any direct holdout plan.
    // The precommitted campaign uses the default case (0).
    let (case, command) = if let Some((number, action)) = command.split_once('-') {
        let i = number.parse::<usize>().map_err(err)?;
        if !(1..24).contains(&i) || !matches!(action, "pause" | "resume") {
            return Err("invalid supplementary interruption".into());
        }
        (i, action)
    } else {
        (0, command)
    };
    let target = Trial::target("learned", case, false);
    match command {
        "run" => {
            let allocation = TransferCredit::from_peer_domains(&refs)?.calibrated(&panel, false)?;
            run(root, &held, &raw, &allocation, &learned)?;
            for t in Trial::donors().chain((6..18).flat_map(|i| {
                [false, true]
                    .into_iter()
                    .flat_map(move |r| ["local", "peers"].map(|a| Trial::target(a, i, r)))
            })) {
                historical(&previous, b, &t)?;
            }
            Ok(())
        }
        "connected" => connected(root, &held, &learned),
        "pause" | "resume" => interrupt(root, &held, command == "resume", target, &learned, &refs),
        _ => Err("unknown allocation command".into()),
    }
}

// Independent studies can be repeated concurrently. A decision and its
// acquisitions within a Study remain strictly sequential. No witness log
// is opened by this path; the shell compares against the archived run later.
fn connected(root: &Path, b: &Bank, c: &TransferCredit<'_>) -> Result<(), String> {
    let out = root.join("connected");
    if std::env::var_os("THIS_HOLDOUT_DRIVERS").is_none() {
        return Err("connected pass needs the pinned native producers".into());
    }
    fs::create_dir(&out).map_err(err)?;
    type Row = ((usize, bool), Value);
    let mut rows = std::thread::scope(|scope| {
        let workers = (0..4)
            .map(|k| {
                let out = &out;
                scope.spawn(move || -> Result<Vec<Row>, String> {
                    let mut part = vec![];
                    for i in (k..24).step_by(4) {
                        for reverse in [false, true] {
                            let t = Trial::target("learned", i, reverse);
                            let s = t.study(b);
                            let mut j = Journal::new(s.clone())?;
                            t.search(b, &mut j, Some(c), 6)?;
                            let answer = t.finish(b, &mut j)?;
                            let log = j.checkpoint()?;
                            if Journal::restore_with_credit(s, &log, c)?.checkpoint()? != log {
                                return Err("connected checkpoint mismatch".into());
                            }
                            fs::write(out.join(t.slug() + ".json"), &log).map_err(err)?;
                            part.push(((i, reverse), answer));
                        }
                    }
                    Ok(part)
                })
            })
            .collect::<Vec<_>>();
        let mut rows = vec![];
        for w in workers {
            rows.extend(w.join().map_err(|_| "producer worker failed")??);
        }
        Ok::<_, String>(rows)
    })?;
    rows.sort_by_key(|r| r.0);
    let lines = rows
        .iter()
        .map(|(_, r)| format!("{r}\n"))
        .collect::<String>();
    fs::write(out.join("runs.jsonl"), lines).map_err(err)
}
