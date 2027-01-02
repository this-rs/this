use super::*;
const CONDITIONAL: [&str; 3] = ["local", "compact", "scoped"];
const DUAL: [&str; 4] = ["local", "informed", "dual", "blind"];
type Live = [Vec<usize>; 3];
type Lives = BTreeMap<String, Live>;
fn verify_signal(ordinary: &Value, scoped: &Value, permanent: bool) -> Result<()> {
    let answers = arr(field(ordinary, "answers")?)?;
    let first = answers.iter().position(Value::is_null);
    if !permanent || first.is_none() {
        req(ordinary == scoped, "changed run without a factor refusal")?;
    } else {
        let paid = first.ok_or("missing paid refusal")? + 1;
        for f in ["plan", "answers"] {
            let a = arr(field(ordinary, f)?)?;
            let b = arr(field(scoped, f)?)?;
            req(
                a.get(..paid).is_some() && a.get(..paid) == b.get(..paid),
                "anticipated factor refusal",
            )?;
        }
        req(
            arr(field(scoped, "answers")?)?
                .iter()
                .filter(|v| v.is_null())
                .count()
                == 1,
            "retried a certified unavailable factor",
        )?;
        req(
            field(scoped, "journal")? != field(ordinary, "journal")?,
            "unrecorded factor refusal",
        )?;
    }
    Ok(())
}
fn subset(a: &[usize], b: &[usize]) -> bool {
    a.iter().all(|x| b.contains(x))
}
fn strict(a: &[usize], b: &[usize]) -> bool {
    a.len() < b.len() && subset(a, b)
}
fn verify_case(row: &Value, case: &Case, decisions: &mut Decisions, dual: bool) -> Result<Lives> {
    let permanent = case.scenario == 1;
    let arms: &[&str] = if dual { &DUAL } else { &CONDITIONAL };
    let sources: &[(&str, &str)] = if dual {
        &[("informed", "local"), ("dual", "blind")]
    } else {
        &[("scoped", "compact")]
    };
    let mut live = Lives::new();
    for (i, a) in arms.iter().enumerate() {
        let run = field(row, a)?;
        // Distinct policy IDs are scoped only to certified permanent cases. Public
        // prefix through paid refusal is checked separately against the blind twin.
        let policy = if permanent && sources.iter().any(|(s, _)| s == a) {
            i + arms.len()
        } else {
            i
        };
        let result = check_run_budget(run, policy, case, decisions, 6, true)?;
        let steps = num(field(run, "steps")?)?;
        req(steps > 0 && steps <= 12_000_000, "steps out of bounds")?;
        live.insert((*a).into(), result);
    }
    for (scoped, ordinary) in sources {
        verify_signal(field(row, ordinary)?, field(row, scoped)?, permanent)?;
    }
    let comparisons: &[(&str, &str)] = if dual {
        &[("dual", "local"), ("dual", "informed"), ("blind", "local")]
    } else {
        &[("compact", "local"), ("scoped", "local")]
    };
    for (a, b) in comparisons {
        for (i, d) in AXES.iter().enumerate() {
            req(
                subset(&live[*a][i], &live[*b][i]),
                &format!("{a} lost {b} information on {d}"),
            )?;
        }
    }
    Ok(live)
}
fn report(arms: &[&str]) -> Value {
    let mut out = json!({});
    for a in arms {
        out[*a] = json!({"plans":0,"purchases":0,"refusals":0,"steps":0,"checks":0,"singletons":counts(),"strict_subsets":counts(),"extra_singletons":counts()});
    }
    if arms.contains(&"dual") {
        out["dual"]["strict_subsets_vs_informed"] = counts();
        out["dual"]["extra_singletons_vs_informed"] = counts();
        out["informed"]["lost_singletons_vs_local"] = counts();
    }
    out
}
fn add(out: &mut Value, k: &str, n: usize) -> Result<()> {
    out[k] = json!(
        num(field(out, k)?)?
            .checked_add(n)
            .ok_or("counter overflow")?
    );
    Ok(())
}
fn tally(out: &mut Value, row: &Value, live: &Lives) -> Result<()> {
    let arms: Vec<_> = obj(out)?.keys().cloned().collect();
    for a in arms {
        let run = field(row, &a)?;
        let totals = &mut out[&a];
        add(totals, "plans", 1)?;
        add(totals, "purchases", arr(field(run, "plan")?)?.len())?;
        add(
            totals,
            "refusals",
            arr(field(run, "answers")?)?
                .iter()
                .filter(|v| v.is_null())
                .count(),
        )?;
        for k in ["steps", "checks"] {
            add(totals, k, num(field(run, k)?)?)?;
        }
        for (i, d) in AXES.iter().enumerate() {
            let n = &live[&a][i];
            let old = &live["local"][i];
            add(&mut totals["singletons"], d, usize::from(n.len() == 1))?;
            add(
                &mut totals["strict_subsets"],
                d,
                usize::from(strict(n, old)),
            )?;
            add(
                &mut totals["extra_singletons"],
                d,
                usize::from(n.len() == 1 && old.len() > 1),
            )?;
        }
    }
    if out.get("dual").is_some() {
        for (i, d) in AXES.iter().enumerate() {
            let n = &live["dual"][i];
            let inf = &live["informed"][i];
            let local = &live["local"][i];
            add(
                &mut out["dual"]["strict_subsets_vs_informed"],
                d,
                usize::from(strict(n, inf)),
            )?;
            add(
                &mut out["dual"]["extra_singletons_vs_informed"],
                d,
                usize::from(n.len() == 1 && inf.len() > 1),
            )?;
            add(
                &mut out["informed"]["lost_singletons_vs_local"],
                d,
                usize::from(local.len() == 1 && inf.len() > 1),
            )?;
        }
    }
    Ok(())
}
pub(super) fn verify(raw: &[u8], dual: bool) -> Result<Value> {
    let arms: &[&str] = if dual { &DUAL } else { &CONDITIONAL };
    let rows = viability::index_panel(raw, arms)?;
    let mut decisions = Decisions::new();
    let mut totals = report(arms);
    let mut scenarios = json!({});
    for s in SCENARIOS {
        scenarios[s] = report(arms);
    }
    for case in universe() {
        let row = &rows[&case];
        let live = verify_case(row, &case, &mut decisions, dual)?;
        tally(&mut totals, row, &live)?;
        tally(&mut scenarios[SCENARIOS[case.scenario]], row, &live)?;
    }
    let mut result =
        json!({"sha256":digest(raw),"rows":rows.len(),"totals":totals,"scenarios":scenarios});
    if dual {
        result["guard_worlds_across_orders"] = json!(
            num(&result["totals"]["dual"]["plans"])?
                + num(&result["scenarios"]["permanent"]["blind"]["plans"])?
        );
    }
    Ok(result)
}
#[cfg(test)]
mod tests {
    use super::*;
    fn trial(plan: Vec<&str>, answers: Value, journal: &str) -> Value {
        json!({"plan":plan,"answers":answers,"journal":journal})
    }
    #[test]
    fn no_change_without_paid_permanent_refusal() {
        let a = trial(vec!["brain/0", "3d/0"], json!([null, 1]), "a");
        let b = trial(vec!["brain/0", "3d/1"], json!([null, 1]), "b");
        assert!(verify_signal(&a, &b, false).is_err());
        let ordinary = trial(vec!["brain/0", "3d/0"], json!([0, 1]), "a");
        let changed = trial(vec!["brain/0", "3d/1"], json!([0, 1]), "b");
        assert!(verify_signal(&ordinary, &changed, true).is_err());
        verify_signal(&ordinary, &ordinary, true).unwrap();
    }
    #[test]
    fn paid_prefix_and_no_unrecorded_retry() {
        let a = trial(
            vec!["3d/0", "brain/0", "brain/1"],
            json!([1, null, null]),
            "a",
        );
        let valid = trial(vec!["3d/0", "brain/0", "game/1"], json!([1, null, 0]), "b");
        verify_signal(&a, &valid, true).unwrap();
        for bad in [
            trial(vec!["3d/1", "brain/0", "game/1"], json!([1, null, 0]), "b"),
            trial(
                vec!["3d/0", "brain/0", "brain/1"],
                json!([1, null, null]),
                "b",
            ),
            trial(vec!["3d/0", "brain/0", "game/1"], json!([1, null, 0]), "a"),
        ] {
            assert!(verify_signal(&a, &bad, true).is_err());
        }
    }
    #[test]
    fn missing_families_refused() {
        assert!(verify(b"", false).is_err());
        assert!(verify(b"", true).is_err());
    }
}
