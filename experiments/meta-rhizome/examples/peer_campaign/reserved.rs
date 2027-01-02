//! Producer trials of the protected policy. Journal decides every acquisition.
//! The fixed six-purchase reference is independent of the target's allowance.
use super::*;
use std::io::Write;

const ARMS: [(&str, u32); 7] = [
    ("safe6", 6),
    ("safe7", 7),
    ("safe8", 8),
    ("matched7", 7),
    ("matched8", 8),
    ("local7", 7),
    ("local8", 8),
];

fn contract(t: &Trial, b: &Bank, units: u32) -> Result<Study, String> {
    let study = t.study(b);
    if study.units != units || study.steps != u64::from(units) * 2 * SLICE || study.slice != SLICE {
        return Err(format!("unexpected allowance for {}", t.slug()));
    }
    Ok(study)
}

// One canonical six-purchase catalogue per order. The case supplies only
// context identifiers, never observations, for this structural contract.
fn reference(b: &Bank, rotation: usize, reverse: bool) -> Result<Study, String> {
    contract(&Trial::rotated("learned", 0, rotation, reverse), b, 6)
}

fn finish(t: &Trial, b: &Bank, j: &mut Journal, rotation: usize) -> Result<Value, String> {
    let mut row = t.finish(b, j)?;
    row["rotation"] = json!(rotation);
    Ok(row)
}

fn campaign(root: &Path, b: &Bank, learned: &TransferCredit<'_>, live: bool) -> Result<(), String> {
    if live != std::env::var_os("THIS_HOLDOUT_DRIVERS").is_some() {
        return Err("only reserved-live requires the pinned holdout producers".into());
    }
    let dir = root.join(if live { "reserved-live" } else { "reserved" });
    fs::create_dir(&dir).map_err(err)?;
    let references = (0..6)
        .map(|id| reference(b, id / 2, id % 2 == 1))
        .collect::<Result<Vec<_>, _>>()?;
    let mut guards = vec![];
    let mut reports = vec![];
    for study in &references {
        let triple = [
            learned.with_reserve(study, "brain")?,
            learned.with_matched_reserve(study, "brain", 7)?,
            learned.with_matched_reserve(study, "brain", 8)?,
        ];
        for c in &triple {
            reports.push(c.reserve_report().ok_or("missing reserve report")?);
        }
        guards.push(triple);
    }
    save(&dir.join("preparation.json"), &json!(reports))?;
    let mut lines = String::new();
    let mut witnesses = vec![];
    for case in 0..24 {
        for (id, guarded) in guards.iter().enumerate() {
            let (rotation, reverse) = (id / 2, id % 2 == 1);
            if live && (reverse || !matches!((case, rotation), (6, 0) | (6 | 15 | 21, 1))) {
                continue;
            }
            for (arm, units) in ARMS {
                let credit = match arm {
                    "local7" | "local8" => None,
                    "matched7" => Some(&guarded[1]),
                    "matched8" => Some(&guarded[2]),
                    _ => Some(&guarded[0]),
                };
                if live && credit.is_none() {
                    continue;
                }
                let trial = Trial::rotated(arm, case, rotation, reverse);
                let study = contract(&trial, b, units)?;
                let mut j = Journal::new(study)?;
                trial.search(b, &mut j, credit, units as usize)?;
                let row = finish(&trial, b, &mut j, rotation)?;
                let filename = trial.slug() + ".json";
                fs::write(dir.join(&filename), j.checkpoint()?).map_err(err)?;
                if live {
                    witnesses.push((filename, row.to_string()));
                }
                lines.push_str(&format!("{row}\n"));
            }
        }
    }
    fs::write(dir.join("runs.jsonl"), lines).map_err(err)?;
    if live {
        // Do not open any offline witness until all live choices and audits
        // are complete. Each row, including spend and proofs, must match.
        let control = root.join("reserved");
        let rows = fs::read_to_string(control.join("runs.jsonl")).map_err(err)?;
        for (file, row) in witnesses {
            if rows.lines().filter(|line| *line == row).count() != 1
                || fs::read(control.join(&file)).map_err(err)?
                    != fs::read(dir.join(&file)).map_err(err)?
            {
                return Err(format!("producer replay mismatch for {file}"));
            }
        }
    }
    Ok(())
}

pub(super) fn interruption(
    root: &Path,
    b: &Bank,
    learned: &TransferCredit<'_>,
    resume: bool,
    cohort: &str,
) -> Result<(), String> {
    let dir = root.join(cohort);
    let path = dir.join("interrupted");
    let reference = reference(b, 1, false)?;
    let (guarded, t, units) = if cohort == "dual" {
        (
            learned.with_dual_reserve(&reference, "brain")?,
            Trial::rotated("dual", 1, 1, false),
            6,
        )
    } else if b.fresh {
        (
            learned.with_conditional_reserve(&reference, "brain")?,
            Trial::rotated("scoped", 1, 1, false),
            6,
        )
    } else {
        (
            learned.with_matched_reserve(&reference, "brain", 8)?,
            Trial::rotated("matched8", 15, 1, false),
            8,
        )
    };
    let study = contract(&t, b, units)?;
    let left = (units - 3, 2 * u64::from(units - 3) * SLICE);
    if !resume {
        let mut j = Journal::new(study)?;
        let calls = t.search(b, &mut j, Some(&guarded), 3)?;
        if calls.len() != 3 || j.remaining() != left {
            return Err("incomplete protected prefix".into());
        }
        let mut db = Archive::create(&path)?;
        db.append_with_credit(0, &j.checkpoint()?, &guarded)?;
        drop(db);
        // The independent interruption driver kills this process after observing this line.
        println!("DURABLE");
        std::io::stdout().flush().map_err(err)?;
        loop {
            std::thread::park();
        }
    }
    let mut db = Archive::open(&path)?;
    if db.resume(study.clone()).is_ok() || db.resume_with_credit(study.clone(), learned).is_ok() {
        return Err("protected prefix accepted without its reserve".into());
    }
    let (version, mut j) = db.resume_with_credit(study.clone(), &guarded)?;
    let prefix = db.reopen(1)?;
    let prefix_remaining = j.remaining();
    let before = j.purchases().map(|p| p.probe).collect::<Vec<_>>();
    if version != 1 || before.len() != 3 || prefix_remaining != left || prefix != j.checkpoint()? {
        return Err("unexpected protected tip".into());
    }
    t.verify_prefix(b, &j)?;
    let after = t.search(b, &mut j, Some(&guarded), units as usize)?;
    if after.len() != left.0 as usize
        || after.iter().any(|k| before.contains(k))
        || j.remaining() != (0, 0)
    {
        return Err("missing or duplicate purchase after restart".into());
    }
    let outcome = finish(&t, b, &mut j, 1)?;
    let bytes = j.checkpoint()?;
    db.append_with_credit(version, &bytes, &guarded)?;
    drop(db);
    let db = Archive::open(path)?;
    let (tip, cold) = db.resume_with_credit(study, &guarded)?;
    if tip != 2
        || db.reopen(1)? != prefix
        || db.reopen(2)? != bytes
        || cold.checkpoint()? != bytes
        || cold.remaining() != j.remaining()
    {
        return Err("protected archive mismatch".into());
    }
    // Both revisions have been durably written before opening the control.
    let control = fs::read(dir.join(t.slug() + ".json")).map_err(err)?;
    let rows = fs::read_to_string(dir.join("runs.jsonl")).map_err(err)?;
    let row = outcome.to_string();
    if control != bytes || rows.lines().filter(|line| *line == row).count() != 1 {
        return Err("protected restart diverges from the uninterrupted run".into());
    }
    save(
        &dir.join(format!("recovery-{cohort}.json")),
        &json!({"trial":t.slug(),"before":before,"after":after,"prefix":hash(&prefix),
            "head":hash(&bytes),"bytes":bytes.len(),"durable_revisions":tip,
            "prefix_remaining":prefix_remaining,"remaining":j.remaining(),
            "unguarded_rejected":true,"outcome":outcome}),
    )
}

pub fn run(
    command: &str,
    root: &Path,
    b: &Bank,
    learned: &TransferCredit<'_>,
) -> Result<(), String> {
    if !b.holdout {
        return Err("reserve trials require the independent holdout panel".into());
    }
    match command {
        "reserved" | "reserved-live" => campaign(root, b, learned, command == "reserved-live"),
        "reserved-pause" | "reserved-resume" => {
            interruption(root, b, learned, command == "reserved-resume", "reserved")
        }
        _ => Err("unknown protected campaign".into()),
    }
}
