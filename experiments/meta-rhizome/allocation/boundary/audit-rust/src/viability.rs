use super::*;

const REFERENCE: &str = "c50f48c2f1cd1b36fe800bfeaf7593a8087fe48006702a3ed1640e4fafc72f55";
const BUDGETS: [usize; 3] = [6, 7, 8];
const EXTRA: [usize; 2] = [7, 8];
const VARIANTS: [&str; 3] = ["protected", "matched", "local_plus"];
type Live = [Vec<usize>; 3];
pub(super) fn index_panel(raw: &[u8], arms: &[&str]) -> Result<Rows> {
    let expected: BTreeSet<_> = universe().into_iter().collect();
    let mut keys = vec!["scenario", "rotation", "reverse", "classes"];
    keys.extend_from_slice(arms);
    let mut rows = Rows::new();
    for row in jsonl(raw)? {
        exact(&row, &keys)?;
        let classes = arr(field(&row, "classes")?)?;
        req(classes.len() == 3, "invalid classes length")?;
        let case = Case {
            scenario: index(&SCENARIOS, field(&row, "scenario")?)?,
            rotation: num(field(&row, "rotation")?)?,
            reverse: boolean(field(&row, "reverse")?)?,
            classes: [
                optnum(&classes[0])?,
                optnum(&classes[1])?,
                optnum(&classes[2])?,
            ],
        };
        req(
            expected.contains(&case) && !rows.contains_key(&case),
            "invalid or duplicate case",
        )?;
        rows.insert(case, row);
    }
    req(
        rows.len() == expected.len(),
        &format!("missing {} cases", expected.len() - rows.len()),
    )?;
    Ok(rows)
}
fn report() -> Value {
    json!({"plans":0,"purchases":0,"refusals":0,"steps":0,"checks":0,"singletons":0,"strict_subsets":0,"extra_singletons":0,"recovered":0})
}
fn matched_report() -> Value {
    let mut out = report();
    let mut vs = json!({});
    for a in ["local6", "learned6", "local_plus"] {
        vs[a] = json!({"reference_singletons":0,"wins":0,"losses":0,"wins_by_axis":counts(),"losses_by_axis":counts()});
    }
    out["vs"] = vs;
    out
}
fn add(out: &mut Value, k: &str, n: usize) -> Result<()> {
    let old = num(field(out, k)?)?;
    out[k] = json!(old.checked_add(n).ok_or("counter overflow")?);
    Ok(())
}
fn subset(a: &[usize], b: &[usize]) -> bool {
    a.iter().all(|x| b.contains(x))
}
fn tally(out: &mut Value, run: &Value, live: &Live, local: &Live, learned: &Live) -> Result<()> {
    add(out, "plans", 1)?;
    add(out, "purchases", arr(field(run, "plan")?)?.len())?;
    add(
        out,
        "refusals",
        arr(field(run, "answers")?)?
            .iter()
            .filter(|v| v.is_null())
            .count(),
    )?;
    for k in ["steps", "checks"] {
        add(out, k, num(field(run, k)?)?)?;
    }
    for (i, d) in AXES.iter().enumerate() {
        let new = &live[i];
        let old = &local[i];
        let target = &learned[i];
        req(subset(new, old), &format!("lost local information on {d}"))?;
        add(out, "singletons", usize::from(new.len() == 1))?;
        add(out, "strict_subsets", usize::from(new.len() < old.len()))?;
        let extra = new.len() == 1 && old.len() > 1;
        add(out, "extra_singletons", usize::from(extra))?;
        add(out, "recovered", usize::from(extra && target.len() == 1))?;
    }
    Ok(())
}
fn tally_matched(
    out: &mut Value,
    run: &Value,
    live: &Live,
    local: &Live,
    learned: &Live,
    same: &Live,
) -> Result<()> {
    tally(out, run, live, local, learned)?;
    for (arm, reference) in [
        ("local6", local),
        ("learned6", learned),
        ("local_plus", same),
    ] {
        let stats = &mut out["vs"][arm];
        for (i, d) in AXES.iter().enumerate() {
            let new = &live[i];
            let old = &reference[i];
            if arm == "local_plus" {
                req(
                    subset(new, old),
                    &format!("lost same-budget local information on {d}"),
                )?;
            }
            add(stats, "reference_singletons", usize::from(old.len() == 1))?;
            if (new.len() == 1) != (old.len() == 1) {
                let result = if new.len() == 1 { "wins" } else { "losses" };
                add(stats, result, 1)?;
                add(&mut stats[format!("{result}_by_axis")], d, 1)?;
            }
        }
    }
    Ok(())
}
fn all_reports(budgets: &[usize], make: fn() -> Value) -> Value {
    let mut out = json!({});
    for b in budgets {
        out[b.to_string()] = make();
    }
    out
}
fn all_scenarios(budgets: &[usize], make: fn() -> Value) -> Value {
    let mut out = json!({});
    for s in SCENARIOS {
        out[s] = all_reports(budgets, make);
    }
    out
}
pub(super) fn verify(reference: &[u8], protected: &[u8]) -> Result<Value> {
    req(digest(reference) == REFERENCE, "reference drift from #737")?;
    let baseline = index_panel(reference, &ARMS)?;
    let current = index_panel(protected, &VARIANTS)?;
    let mut totals = all_reports(&BUDGETS, report);
    let mut scenarios = all_scenarios(&BUDGETS, report);
    let mut matched = all_reports(&EXTRA, matched_report);
    let mut matched_scenarios = all_scenarios(&EXTRA, matched_report);
    let mut decisions = Decisions::new();
    for case in universe() {
        let local = check_run_budget(
            field(&baseline[&case], "local")?,
            0,
            &case,
            &mut decisions,
            6,
            true,
        )?;
        let learned = check_run_budget(
            field(&baseline[&case], "learned")?,
            2,
            &case,
            &mut decisions,
            6,
            true,
        )?;
        let row = &current[&case];
        exact(field(row, "protected")?, &["6", "7", "8"])?;
        for a in ["matched", "local_plus"] {
            exact(field(row, a)?, &["7", "8"])?;
        }
        let s = SCENARIOS[case.scenario];
        for b in BUDGETS {
            let key = b.to_string();
            let run = field(field(row, "protected")?, &key)?;
            let live = check_run_budget(run, 3, &case, &mut decisions, b, true)?;
            tally(&mut totals[&key], run, &live, &local, &learned)?;
            tally(&mut scenarios[s][&key], run, &live, &local, &learned)?;
        }
        for b in EXTRA {
            let key = b.to_string();
            let run = field(field(row, "matched")?, &key)?;
            let live = check_run_budget(run, 4, &case, &mut decisions, b, true)?;
            let same = check_run_budget(
                field(field(row, "local_plus")?, &key)?,
                5,
                &case,
                &mut decisions,
                b,
                true,
            )?;
            tally_matched(&mut matched[&key], run, &live, &local, &learned, &same)?;
            tally_matched(
                &mut matched_scenarios[s][&key],
                run,
                &live,
                &local,
                &learned,
                &same,
            )?;
        }
    }
    let gains: Vec<_> = BUDGETS
        .iter()
        .map(|b| totals[b.to_string()]["recovered"].clone())
        .collect();
    req(
        gains == vec![json!(0), json!(522), json!(770)],
        "unexpected recovered gains",
    )?;
    Ok(
        json!({"reference_sha256":REFERENCE,"sha256":digest(protected),"rows":current.len(),"totals":totals,"scenarios":scenarios,"matched":{"totals":matched,"scenarios":matched_scenarios}}),
    )
}
pub(super) fn paid_prefix_mutations(row: &Value) -> Result<()> {
    let a = arr(field(row, "classes")?)?;
    req(a.len() == 3, "class tuple")?;
    let c = Case {
        scenario: index(&SCENARIOS, field(row, "scenario")?)?,
        rotation: num(field(row, "rotation")?)?,
        reverse: boolean(field(row, "reverse")?)?,
        classes: [optnum(&a[0])?, optnum(&a[1])?, optnum(&a[2])?],
    };
    let run = field(field(row, "matched")?, "7")?;
    let mut d = Decisions::new();
    check_run_budget(run, 4, &c, &mut d, 7, true)?;
    for n in 0..4 {
        let mut t = run.clone();
        match n {
            0 => {
                t["plan"].as_array_mut().ok_or("plan missing")?.pop();
            }
            1 => t["answers"][0] = Value::Null,
            2 => t["plan"].as_array_mut().ok_or("plan missing")?.reverse(),
            _ => t["live"][0] = json!([]),
        }
        req(
            check_run_budget(&t, 4, &c, &mut d, 7, true).is_err(),
            "paid prefix mutation accepted",
        )?;
    }
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn paid_prefix_actual_oracle() {
        paid_prefix_mutations(
            &decode(include_bytes!("../test-fixture/protected-first.json")).unwrap(),
        )
        .unwrap();
    }
    #[test]
    fn reference_pinned() {
        assert!(
            verify(b"wrong", b"")
                .unwrap_err()
                .to_string()
                .contains("reference drift")
        );
    }
    #[test]
    fn same_budget_inclusion() {
        let old = [vec![0, 1], vec![0], vec![2]];
        let learned = old.clone();
        let live = [vec![0], vec![0], vec![2]];
        let same = [vec![1], vec![0], vec![2]];
        let run = json!({"plan":[],"answers":[],"steps":0,"checks":0});
        assert!(tally_matched(&mut matched_report(), &run, &live, &old, &learned, &same).is_err());
    }
}
