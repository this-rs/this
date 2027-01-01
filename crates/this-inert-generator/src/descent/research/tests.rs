use super::*;

fn test(factor: usize, context: &str) -> Experiment {
    Experiment {
        factor,
        context: context.into(),
        predictions: vec!["left".into(), "right".into()],
        cost: 1,
    }
}
fn sample(source: &str, value: &str) -> Sample {
    Sample {
        source: source.into(),
        value: value.into(),
    }
}
fn campaign() -> Study {
    Study {
        objective: "compose a qualified base across compatible domains".into(),
        revision: 2,
        factors: (0..4)
            .map(|i| Factor {
                id: format!("layer-{i}"),
                scope: Scope::Unknown,
                models: vec!["direct".into(), "inverse".into()],
            })
            .collect(),
        pool: (0..4).map(|i| test(i, &i.to_string())).collect(),
        grafts: (0..2)
            .map(|i| Graft {
                parent: i,
                model: 0,
                child: i + 1,
            })
            .collect(),
        units: 8,
        steps: 20_000_000,
        slice: 1_000_000,
        lambda: 1,
        policy: Policy::Adaptive,
    }
}

#[test]
fn transfer_requires_qualification_and_revocation_reaches_only_descendants() -> Result<(), String> {
    let s = campaign();
    let mut j = Journal::new(s.clone())?;
    for _ in 0..2 {
        j.choices()?.unwrap().check_optimum()?;
        j.step(|i| {
            assert!(i == 0 || i == 3);
            sample("lab", "left")
        })?;
    }
    assert_eq!(j.step(|_| panic!())?, None);
    assert!(
        j.review(test(0, "external"), sample("lab", "left"))
            .is_err()
    );
    assert!(j.review(test(0, "external"), sample("witness", "left"))?);
    assert!(j.review(test(3, "other"), sample("witness", "left"))?);
    for f in [1, 2] {
        j.step(|i| {
            assert_eq!(i, f);
            sample("lab", "left")
        })?;
        let r = j.rounds().last().unwrap().1;
        assert!(r.methods.contains(&Method::Transfer));
        assert_eq!(r.depends, [j.qualified(f - 1).unwrap()]);
        assert!(j.review(test(f, &format!("check-{f}")), sample("witness", "left"))?);
    }
    let old = j.checkpoint()?;
    j.revoke(0, "source withdrawn".into())?;
    for f in [1, 2] {
        assert_eq!(j.live(f), Some(&[0, 1][..]));
        assert!(j.qualified(f).is_none());
    }
    assert!(j.qualified(3).is_some());
    assert_eq!(j.step(|_| panic!())?, None);
    assert!(Journal::restore(s.clone(), &old)?.qualified(2).is_some());
    let restored = Journal::restore(s, &j.checkpoint()?)?;
    assert_eq!(restored.qualified(2), None);
    assert_eq!(j.qualified(3), restored.qualified(3));
    Ok(())
}

#[test]
fn contrary_evidence_cannot_be_cherry_picked_away() -> Result<(), String> {
    let mut s = campaign();
    s.policy = Policy::InOrder;
    let mut j = Journal::new(s)?;
    j.step(|_| sample("lab", "left"))?;
    assert!(j.review(test(0, "a"), sample("validation", "left"))?);
    assert!(!j.review(test(0, "b"), sample("validation", "right"))?);
    assert!(!j.review(test(0, "c"), sample("validation", "left"))?);
    assert_eq!(j.qualified(0), None);
    Ok(())
}

#[test]
fn shared_law_and_residual_partition_use_different_compositions() -> Result<(), String> {
    let mut study = campaign();
    study.grafts.clear();
    study.factors[0].scope = Scope::Universal;
    study.factors[1].models = (0..8).map(|i| i.to_string()).collect();
    let split = |labels: &str, cost| Experiment {
        factor: 1,
        context: labels.into(),
        predictions: labels.chars().map(|x| x.to_string()).collect(),
        cost,
    };
    study.pool = vec![
        test(0, "shared"),
        split("aaaabbbb", 2),
        split("aabbaabb", 3),
    ];
    // The following two binary partitions each leave multiple realizations.
    // Isolate them from the universal factor to check refinement by itself.
    let mut shared = study.clone();
    shared.pool = vec![split("aaaabbbb", 1)];
    shared.factors[1].scope = Scope::Universal;
    let mut j = Journal::new(shared)?;
    j.step(|_| sample("lab", "a"))?;
    assert!(j.reading(0).methods.contains(&Method::Unify));
    study.pool.remove(0);
    let mut j = Journal::new(study)?;
    for _ in 0..2 {
        j.choices()?.unwrap().check_optimum()?;
        j.step(|_| sample("lab", "a"))?;
    }
    assert_eq!(j.reading(0).methods, [Method::Diversify]);
    assert!(j.reading(1).methods.contains(&Method::Refine));
    assert_eq!(j.live(1), Some(&[0, 1][..]));
    Ok(())
}
