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
    match command {
        "fresh-pause" | "fresh-resume" if !live => {
            return reserved::interruption(root, b, learned, command == "fresh-resume");
        }
        "fresh" if !live => (),
        "fresh-live" if live => (),
        _ => return Err("only fresh-live requires THIS_FRESH_DRIVERS".into()),
    }
    let dir = root.join(if live { "fresh-live" } else { "fresh" });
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
        let start = Instant::now();
        let legacy = learned.with_reserve(&reference, "brain")?;
        *timings.entry("prepare_v1").or_default() += start.elapsed().as_micros();
        let start = Instant::now();
        let compact = learned.with_conditional_reserve(&reference, "brain")?;
        *timings.entry("prepare_conditional").or_default() += start.elapsed().as_micros();
        for c in [&legacy, &compact] {
            reports.push(c.reserve_report().ok_or("missing preparation")?);
        }
        for case in 0..24 {
            for (arm, credit) in [
                ("local", None),
                ("safe6", Some(&legacy)),
                ("compact", Some(&compact)),
                ("scoped", Some(&compact)),
                ("informed", None),
            ] {
                if live && (rotation != case % 3 || !matches!(arm, "local" | "scoped")) {
                    continue;
                }
                let t = Trial::rotated(arm, case, rotation, reverse);
                let mut j = Journal::new(t.study(b))?;
                let start = Instant::now();
                let calls = t.search(b, &mut j, credit, 6)?;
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
                if live && bytes != fs::read(root.join("fresh").join(path)).map_err(err)? {
                    return Err("live producer drift".into());
                }
            }
        }
    }
    eprintln!("search and preparation microseconds {}", json!(timings));
    save(&dir.join("preparation.json"), &json!(reports))?;
    fs::write(dir.join("runs.jsonl"), rows).map_err(err)
}
