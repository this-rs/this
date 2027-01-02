//! Frozen paired cohort. The same Journal receives only paid readings.
//! Timing stays outside the deterministic receipts.
use super::*;
use std::time::Instant;

pub fn run(
    command: &str,
    root: &Path,
    b: &Bank,
    learned: &TransferCredit<'_>,
) -> Result<(), String> {
    let live = std::env::var_os("THIS_FRESH_DRIVERS").is_some();
    let scale = command == "dual-scale";
    let dual = command.starts_with("dual");
    let cohort = if dual { "dual" } else { "fresh" };
    match command.strip_prefix(cohort) {
        Some("-pause" | "-resume") if !live => {
            return reserved::interruption(root, b, learned, command.ends_with("-resume"), cohort);
        }
        Some("" | "-scale") if !live && (scale || command == cohort) => (),
        Some("-live") if live => (),
        _ => return Err("only live runs require THIS_FRESH_DRIVERS".into()),
    }
    let dir = root.join(command);
    fs::create_dir(&dir).map_err(err)?;
    save(&dir.join("monitor.json"), &b.monitor)?;
    let mut reports = vec![];
    let mut rows = String::new();
    let mut timings = BTreeMap::<&str, u128>::new();
    for order in 0..6 {
        let (rotation, reverse) = (order / 2, order % 2 != 0);
        if live && reverse {
            continue;
        }
        let reference = Trial::rotated("learned", 0, rotation, reverse).study(b);
        let mut prepare = |label, c: &TransferCredit<'_>, start: Instant| -> Result<(), String> {
            *timings.entry(label).or_default() += start.elapsed().as_micros();
            reports.push(c.reserve_report().ok_or("missing preparation")?);
            Ok(())
        };
        let start = Instant::now();
        let arms = if dual {
            let guard = learned.with_dual_reserve(&reference, "brain")?;
            prepare("prepare_dual", &guard, start)?;
            if scale {
                vec![("local", None), ("informed", None), ("dual", Some(guard))]
            } else {
                vec![("dual", Some(guard))]
            }
        } else {
            let legacy = learned.with_reserve(&reference, "brain")?;
            prepare("prepare_v1", &legacy, start)?;
            let start = Instant::now();
            let compact = learned.with_conditional_reserve(&reference, "brain")?;
            prepare("prepare_conditional", &compact, start)?;
            vec![
                ("local", None),
                ("safe6", Some(legacy)),
                ("compact", Some(compact.clone())),
                ("scoped", Some(compact)),
                ("informed", None),
            ]
        };
        for case in if scale { 24..24 * 12 } else { 0..24 } {
            for (arm, credit) in &arms {
                let arm = *arm;
                if live && (rotation != case % 3 || !matches!(arm, "local" | "scoped" | "dual")) {
                    continue;
                }
                let t = Trial::rotated(arm, case, rotation, reverse);
                let mut j = Journal::new(t.study(b))?;
                let start = Instant::now();
                let calls = t.search(b, &mut j, credit.as_ref(), 6)?;
                *timings.entry(arm).or_default() += start.elapsed().as_micros();
                if calls.len() != 6 || j.remaining() != (0, 0) {
                    return Err("incomplete search".into());
                }
                let mut row = t.finish(b, &mut j)?;
                row["rotation"] = json!(rotation);
                let path = t.slug() + ".json";
                let bytes = j.checkpoint()?;
                fs::write(dir.join(&path), &bytes).map_err(err)?;
                rows.push_str(&format!("{row}\n"));
                if live && bytes != fs::read(root.join(cohort).join(path)).map_err(err)? {
                    return Err("live producer drift".into());
                }
            }
        }
    }
    eprintln!("search and preparation microseconds {}", json!(timings));
    save(&dir.join("preparation.json"), &json!(reports))?;
    fs::write(dir.join("runs.jsonl"), rows).map_err(err)
}
