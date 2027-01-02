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

fn one_component(id: &str) -> Study {
    let mut study = campaign();
    study.objective = id.into();
    study.factors.truncate(1);
    study.grafts.clear();
    study.pool = vec![test(0, "initial"), test(0, "further")];
    study
}

fn qualified_source(id: &str) -> Result<Journal, String> {
    let mut j = Journal::new(one_component(id))?;
    j.step(|_| sample(&format!("{id}/reading"), "left"))?;
    assert!(j.review(test(0, "control"), sample(&format!("{id}/witness"), "left"))?);
    Ok(j)
}

#[test]
fn transfer_has_no_authority_and_requires_pinned_replay() -> Result<(), String> {
    let donor = qualified_source("a")?;
    let credit = TransferCredit::from_qualified(&[&donor])?;
    let study = one_component("b");
    let mut j = Journal::new(study.clone())?;
    j.proposals(Some(&credit))?.unwrap().check_optimum()?;
    // Different observed outcome from the donor, without a change of criteria.
    j.step_with_credit(&credit, |_| sample("b/reading", "right"))?;
    assert_eq!(j.live(0), Some([1].as_slice()));
    assert_eq!(j.qualified(0), None);
    assert_eq!(j.reading(0).alternatives["pool"][0]["credit"]["trials"], 1);
    // Revert on the next step without losing or refunding anything.
    j.step(|_| sample("b/another", "right"))?;
    assert!(j.reading(1).alternatives["pool"][0].get("credit").is_none());
    assert_eq!(j.remaining(), (6, 16_000_000));
    assert!(
        j.review(test(0, "outside"), sample("a/reading", "right"))
            .is_err()
    );
    assert!(j.review(test(0, "outside"), sample("b/witness", "right"))?);
    assert!(TransferCredit::from_qualified(&[&j]).is_err());
    let bytes = j.checkpoint()?;
    let other = qualified_source("c")?;
    let wrong = TransferCredit::from_qualified(&[&other])?;
    assert!(Journal::restore(study.clone(), &bytes).is_err());
    assert!(Journal::restore_with_credit(study.clone(), &bytes, &wrong).is_err());
    let reopened = Journal::restore_with_credit(study.clone(), &bytes, &credit)?;
    assert_eq!(reopened.checkpoint()?, bytes);
    assert_eq!(reopened.remaining(), j.remaining());
    for path in [
        "/transfer/steps/0",
        "/events/0/Acquire/alternatives/pool/0/credit/gain",
    ] {
        let mut tampered: Value = serde_json::from_slice(&bytes).unwrap();
        *tampered.pointer_mut(path).unwrap() = json!(123);
        assert!(
            Journal::restore_with_credit(
                study.clone(),
                &serde_json::to_vec(&tampered).unwrap(),
                &credit
            )
            .is_err()
        );
    }
    Ok(())
}

#[test]
fn no_credit_from_a_repeated_or_revoked_qualification() -> Result<(), String> {
    let mut provider = qualified_source("source")?;
    assert!(TransferCredit::from_qualified(&[]).is_err());
    assert!(TransferCredit::from_qualified(&[&provider, &provider]).is_err());
    let unreviewed = Journal::new(one_component("no review"))?;
    assert!(TransferCredit::from_qualified(&[&unreviewed]).is_err());
    let credit = TransferCredit::from_qualified(&[&provider])?;
    let mut target = Journal::new(one_component("source"))?;
    assert!(target.step_with_credit(&credit, |_| panic!()).is_err());
    let mut independent = one_component("new");
    independent.factors[0].scope = Scope::Parameter;
    let mut j = Journal::new(independent.clone())?;
    j.step_with_credit(&credit, |_| sample("labs", "left"))?;
    assert_eq!(j.reading(0).alternatives["pool"][0]["credit"]["trials"], 0);
    assert_eq!(
        j.reading(0).alternatives["pool"][0]["credit"]["penalty"],
        10
    );
    let mut collision = Journal::new(independent.clone())?;
    assert!(
        collision
            .step_with_credit(&credit, |_| sample("source/reading", "left"))
            .is_err()
    );
    assert_eq!(collision.live(0), Some([0, 1].as_slice()));
    let failed = collision.checkpoint()?;
    assert_eq!(
        Journal::restore_with_credit(independent, &failed, &credit)?.remaining(),
        (7, 18_000_000)
    );
    provider.revoke(0, "source audit withdrawn".into())?;
    assert!(TransferCredit::from_qualified(&[&provider]).is_err());
    Ok(())
}

#[test]
fn acquired_yield_breaks_a_tie_without_making_the_source_a_premise() -> Result<(), String> {
    let mut study = one_component("training");
    study.factors[0].models = (0..5).map(|i| i.to_string()).collect();
    let partition = |k| Experiment {
        factor: 0,
        context: format!("cut-{k}"),
        predictions: (0..5).map(|i| (i < k).to_string()).collect(),
        cost: 1,
    };
    study.pool = vec![partition(2), partition(1)];
    let mut source = Journal::new(study.clone())?;
    for _ in 0..2 {
        source.step(|i| sample(&format!("training-{i}"), "true"))?;
    }
    let control = Experiment {
        factor: 0,
        context: "separate".into(),
        predictions: study.factors[0].models.clone(),
        cost: 1,
    };
    assert!(source.review(control, sample("external", "0"))?);
    let credit = TransferCredit::from_qualified(&[&source])?;

    study.objective = "unseen".into();
    study.pool = vec![partition(3), partition(2)];
    let mut cold = Journal::new(study.clone())?;
    cold.step(|_| sample("cold", "false"))?;
    assert_eq!(cold.reading(0).probe, 0);
    let mut warm = Journal::new(study)?;
    warm.proposals(Some(&credit))?.unwrap().check_optimum()?;
    warm.step_with_credit(&credit, |_| sample("warm", "false"))?;
    assert_eq!(warm.reading(0).probe, 1);
    assert_eq!(
        warm.reading(0).alternatives["pool"][1]["credit"]["gain"],
        12
    );
    assert_eq!(warm.live(0), Some([2, 3, 4].as_slice()));
    assert_eq!(warm.remaining(), cold.remaining());
    Ok(())
}

#[test]
fn peer_filter_is_per_factor_and_pinned_on_recovery() -> Result<(), String> {
    let source = qualified_source("a")?;
    let credit = TransferCredit::from_peer_domains(&[&source])?;
    let mut study = one_component("b");
    let mut other = study.factors[0].clone();
    other.id = "neighbor".into();
    study.factors.push(other);
    study.pool = vec![test(0, "local"), test(1, "other")];
    let mut j = Journal::new(study.clone())?;
    j.step_with_credit(&credit, |_| sample("b/r", "left"))?;
    let pool = &j.reading(0).alternatives["pool"];
    assert_eq!(pool[0]["credit"]["trials"], 0);
    assert_eq!(pool[1]["credit"]["trials"], 1);
    let bytes = j.checkpoint()?;
    let unrestricted = TransferCredit::from_qualified(&[&source])?;
    assert!(Journal::restore_with_credit(study.clone(), &bytes, &unrestricted).is_err());
    let saved = Journal::restore_with_credit(study, &bytes, &credit)?;
    assert_eq!(saved.checkpoint()?, bytes);
    Ok(())
}

#[test]
fn refused_probe_is_charged_once_without_making_it_a_premise() -> Result<(), String> {
    let study = one_component("denied");
    let source = qualified_source("a")?;
    let credit = TransferCredit::from_peer_domains(&[&source])?;
    let mut j = Journal::new(study.clone())?;
    j.step_observed(Some(&credit), |_| Err("receipt".into()))?;
    assert_eq!(j.rounds().count(), 0);
    assert_eq!(j.live(0), Some([0, 1].as_slice()));
    assert_eq!(j.remaining(), (7, 18_000_000));
    let refused = j.purchases().next().unwrap().probe;
    let mut cold = Journal::restore_with_credit(study.clone(), &j.checkpoint()?, &credit)?;
    cold.step_observed(Some(&credit), |i| {
        assert_ne!(i, refused);
        Ok(sample("usable", "left"))
    })?;
    assert!(
        cold.review(test(0, "review"), sample("receipt", "left"))
            .is_err()
    );
    assert_eq!(cold.purchases().count(), 2);
    assert_eq!(cold.live(0), Some([0].as_slice()));
    assert!(cold.step(|_| panic!())?.is_none());
    let bytes = cold.checkpoint()?;
    assert_eq!(
        Journal::restore_with_credit(study, &bytes, &credit)?.checkpoint()?,
        bytes
    );
    Ok(())
}

#[test]
fn refusal_receipts_cannot_be_recycled_as_different_observations() -> Result<(), String> {
    let study = one_component("refusal");
    for positive in [false, true] {
        let mut j = Journal::new(study.clone())?;
        j.step_observed(None, |_| Err("denied".into()))?;
        let err = j.step_observed(None, |_| {
            if positive {
                Ok(sample("denied", "left"))
            } else {
                Err("denied".into())
            }
        });
        assert!(err.is_err());
        assert_eq!(j.rounds().count(), 0);
        assert_eq!(j.purchases().count(), 1);
        assert_eq!(j.live(0), Some([0, 1].as_slice()));
        let bytes = j.checkpoint()?;
        assert_eq!(
            Journal::restore(study.clone(), &bytes)?.checkpoint()?,
            bytes
        );
    }
    Ok(())
}

fn refused_block(id: &str, credit: &TransferCredit<'_>) -> Result<[Comparison; 2], String> {
    let pair = |reverse: bool| -> Result<Comparison, String> {
        let mut s = one_component(id);
        s.units = 2;
        for p in &mut s.pool {
            p.context = format!("{id}/{}", p.context);
        }
        if reverse {
            s.pool.reverse();
        }
        let run = |source: Option<&TransferCredit<'_>>| -> Result<Journal, String> {
            let mut j = Journal::new(s.clone())?;
            for _ in 0..2 {
                j.step_observed(source, |i| Err(s.pool[i].context.clone()))?;
            }
            Ok(j)
        };
        Ok(Comparison {
            local: run(None)?,
            transferred: run(Some(credit))?,
            challenges: vec![Challenge {
                receipt: format!("{id}/reserved"),
                observed: None,
                predictions: vec![None, None],
            }],
        })
    };
    Ok([pair(false)?, pair(true)?])
}

#[test]
fn calibrated_replay_rejects_repeated_cases_policy_and_contract_drift() -> Result<(), String> {
    let donor = qualified_source("source")?;
    let raw = || TransferCredit::from_peer_domains(&[&donor]);
    let c = raw()?;
    let mut panel = [refused_block("first", &c)?, refused_block("second", &c)?];
    let repeated = [refused_block("first", &c)?, refused_block("first", &c)?];
    assert!(raw()?.calibrated(&repeated, true).is_err());
    let partial = raw()?.calibrated(&panel[..1], true)?;
    assert!(!partial.calibration.as_ref().unwrap().defer("layer-0"));
    let learned = raw()?.calibrated(&panel, true)?;
    assert!(learned.calibration.as_ref().unwrap().defer("layer-0"));
    let mut target = one_component("third");
    target.units = 2;
    let mut j = Journal::new(target.clone())?;
    j.step_observed(Some(&learned), |_| Err("fresh".into()))?;
    let bytes = j.checkpoint()?;
    let allocation = raw()?.calibrated(&panel, false)?;
    for wrong in [&partial, &allocation, &c] {
        assert!(Journal::restore_with_credit(target.clone(), &bytes, wrong).is_err());
    }
    let mut restored = Journal::restore_with_credit(target.clone(), &bytes, &learned)?;
    assert!(
        restored
            .step_with_credit(&learned, |_| sample("first/reserved", "left"))
            .is_err()
    );
    let mut changed = target.clone();
    changed.pool[0].cost = 2;
    let mut unrelated = Journal::new(changed)?;
    assert!(unrelated.step_with_credit(&learned, |_| panic!()).is_err());
    assert_eq!(unrelated.remaining().0, 2);
    panel[0][1].challenges[0].observed = Some("tampered".into());
    assert!(raw()?.calibrated(&panel, true).is_err());
    Ok(())
}

#[test]
fn reserve_is_pinned_and_replays_paid_out_of_contract_failures() -> Result<(), String> {
    let source = qualified_source("donor")?;
    let raw = TransferCredit::from_peer_domains(&[&source])?;
    let cases = [
        refused_block("first", &raw)?,
        refused_block("second", &raw)?,
    ];
    let mut study = one_component("target");
    study.units = 2;
    assert!(raw.with_reserve(&study, "layer-0").is_err());
    let learned = raw.calibrated(&cases, true)?;
    assert!(learned.with_reserve(&study, "unknown").is_err());
    let guarded = learned.with_reserve(&study, "layer-0")?;
    let report = guarded.reserve_report().unwrap();
    assert_eq!(report["worlds"], 5);
    assert_eq!(report["need"], 2);
    assert!(guarded.with_reserve(&study, "layer-0").is_err());

    assert!(learned.with_matched_reserve(&study, "layer-0", 3).is_err());
    let matched = learned.with_matched_reserve(&study, "layer-0", 2)?;
    let mut short = study.clone();
    short.steps = 1;
    let mut changed = study.clone();
    changed.pool[0].predictions.reverse();
    let mut reduced = study.clone();
    reduced.units = 1;
    for bad in [short, changed, reduced] {
        let mut j = Journal::new(bad)?;
        assert!(j.step_with_credit(&guarded, |_| panic!()).is_err());
        assert_eq!(j.purchases().count(), 0);
    }
    let mut j = Journal::new(study.clone())?;
    j.step_with_credit(&guarded, |_| sample("ok", "left"))?;
    assert!(j.step(|_| panic!()).is_err());
    let data = j.checkpoint()?;
    assert!(Journal::restore_with_credit(study.clone(), &data, &matched).is_err());
    assert!(Journal::restore_with_credit(study.clone(), &data, &learned).is_err());
    let mut tamper: Value = serde_json::from_slice(&data).unwrap();
    tamper["events"][0]["Acquire"]["alternatives"]["pool"][0]["allocation"]["reserve"]["margin"] =
        json!(999);
    assert!(
        Journal::restore_with_credit(
            study.clone(),
            &serde_json::to_vec(&tamper).unwrap(),
            &guarded
        )
        .is_err()
    );
    for y in [Err("late outage".to_string()), Ok(sample("wrong", "right"))] {
        let mut cold = Journal::restore_with_credit(study.clone(), &data, &guarded)?;
        assert!(cold.step_observed(Some(&guarded), |_| y).is_err());
        assert_eq!(cold.remaining().0, 0);
        assert_eq!(cold.live(0), Some(&[0][..]));
        assert_eq!(cold.predict(&test(0, "later")), None);
        assert!(
            cold.review(test(0, "independent"), sample("later", "left"))
                .is_err()
        );
        assert_eq!(cold.qualified(0), None);
        let receipt = cold.checkpoint()?;
        assert_eq!(
            Journal::restore_with_credit(study.clone(), &receipt, &guarded)?.checkpoint()?,
            receipt
        );
    }
    Ok(())
}

#[test]
fn reserve_reopens_only_distinct_probes_after_a_refusal() -> Result<(), String> {
    let source = qualified_source("donor")?;
    let raw = TransferCredit::from_peer_domains(&[&source])?;
    let panel = [refused_block("case", &raw)?];
    let mut study = one_component("trial");
    study.units = 2;
    let guarded = raw
        .calibrated(&panel, true)?
        .with_reserve(&study, "layer-0")?;
    let mut j = Journal::new(study.clone())?;
    j.step_observed(Some(&guarded), |_| Err("first failure".into()))?;
    assert_eq!(j.live(0), Some(&[0, 1][..]));
    let refused = j.purchases().next().unwrap().probe;
    let mut cold = Journal::restore_with_credit(study, &j.checkpoint()?, &guarded)?;
    cold.step_with_credit(&guarded, |i| {
        assert_ne!(i, refused);
        sample("new", "right")
    })?;
    assert_eq!(cold.live(0), Some(&[1][..]));
    assert_eq!(cold.qualified(0), None);
    Ok(())
}

#[test]
fn structural_and_ordinary_refusals_do_not_share_a_continuation() -> Result<(), String> {
    let source = qualified_source("donor")?;
    let raw = TransferCredit::from_peer_domains(&[&source])?;
    let panel = [refused_block("case", &raw)?];
    let mut study = one_component("trial");
    study.units = 2;
    let learned = raw.calibrated(&panel, true)?;
    let legacy = learned.with_reserve(&study, "layer-0")?;
    let guard = learned.with_conditional_reserve(&study, "layer-0")?;
    assert_eq!(
        legacy.reserve_report().unwrap()["best"],
        guard.reserve_report().unwrap()["best"]
    );
    let mut j = Journal::new(study.clone())?;
    assert!(j.step_scoped(Some(&legacy), |_| panic!()).is_err());
    assert_eq!(j.remaining().0, 2);
    j.step_scoped(Some(&guard), |_| {
        Err(Refusal::Factor("missing prerequisite".into()))
    })?;
    let bytes = j.checkpoint()?;
    assert!(Journal::restore_with_credit(study.clone(), &bytes, &legacy).is_err());
    let mut cold = Journal::restore_with_credit(study.clone(), &bytes, &guard)?;
    assert!(cold.purchases().next().unwrap().factor_wide);
    assert_eq!(cold.step_observed(Some(&guard), |_| panic!())?, None);
    assert_eq!(cold.remaining().0, 1);
    assert_eq!(cold.live(0), Some(&[0, 1][..]));

    let mut transient = Journal::new(study.clone())?;
    transient.step_scoped(Some(&guard), |_| Err(Refusal::Probe("timeout".into())))?;
    let mut cold = Journal::restore_with_credit(study, &transient.checkpoint()?, &guard)?;
    cold.step_observed(Some(&guard), |_| Ok(sample("returned", "right")))?;
    assert_eq!(cold.live(0), Some(&[1][..]));
    assert_eq!(cold.remaining().0, 0);
    Ok(())
}

#[test]
fn dual_never_upgrades_a_timeout_and_replays_a_late_certificate_failure() -> Result<(), String> {
    let source = qualified_source("donor")?;
    let raw = TransferCredit::from_peer_domains(&[&source])?;
    let panel = [refused_block("case", &raw)?];
    let mut study = one_component("trial");
    study.units = 2;
    let guard = raw
        .calibrated(&panel, true)?
        .with_dual_reserve(&study, "layer-0")?;
    assert_eq!(guard.reserve_report().unwrap()["worlds"], 6);
    let mut j = Journal::new(study.clone())?;
    j.step_observed(Some(&guard), |_| Err("timeout".into()))?;
    assert!(
        j.step_scoped(Some(&guard), |_| Err(Refusal::Factor("late".into())))
            .is_err()
    );
    assert_eq!(j.remaining().0, 0);
    let bytes = j.checkpoint()?;
    assert_eq!(
        Journal::restore_with_credit(study.clone(), &bytes, &guard)?.checkpoint()?,
        bytes
    );
    let mut local = Journal::new(study.clone())?;
    local.step(|_| sample("ok", "left"))?;
    assert!(
        local
            .step_scoped(None, |_| Err(Refusal::Factor("inconsistent".into())))
            .is_err()
    );
    assert_eq!(local.remaining().0, 0);
    Journal::restore(study, &local.checkpoint()?)?;
    Ok(())
}
