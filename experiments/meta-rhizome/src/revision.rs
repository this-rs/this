//! Fault injection outside the comparative protocol. No reserved label used.
use super::*;

pub fn trace() -> Result<Value, String> {
    let b = fluids::bench();
    let (mut study, _) = b.campaign(Policy::InOrder, 1, 4);
    study.objective = "rheometer correction".into();
    study.steps += SLICE; // cold reconstruction after withdrawing the bad reading
    let find = |factor, fluid: &str| {
        b.train
            .iter()
            .find(|c| c.factor == factor && c.context.starts_with(fluid))
            .unwrap()
    };
    let gum = find(5, "gum ");
    let oil = find(5, "oil ");
    let balance = find(0, "water ");
    let mut biased = gum.experiment();
    biased.context.push_str(" / uncalibrated channel");
    let wrong = Sample {
        source: "injected/linear".into(),
        value: gum.predictions[0].clone(),
    };
    study.pool = vec![
        balance.experiment(),
        oil.experiment(),
        biased,
        gum.experiment(),
    ];
    let samples = [balance.sample(), oil.sample(), wrong, gum.sample()];
    let mut j = Journal::new(study.clone())?;
    for _ in 0..3 {
        j.step(|i| samples[i].clone())?;
    }
    assert_eq!(j.live(5).unwrap(), [0]); // conditional linear law
    let preserved = j.readings(0).unwrap().to_vec();
    let mut j = Journal::restore(study.clone(), &j.checkpoint()?)?;
    j.step(|i| samples[i].clone())?;
    assert!(j.live(5).unwrap().is_empty());
    assert_eq!(j.predict(&gum.experiment()), None);
    j.withdraw(
        2,
        "channel reports linear extrapolation instead of stress".into(),
    )?;
    let j = Journal::restore(study, &j.checkpoint()?)?;
    assert_eq!(j.live(5).unwrap(), [2]); // conditional polymer branch
    assert_eq!(j.readings(0).unwrap(), preserved);
    assert_eq!(j.live(0).unwrap(), [1]);
    assert_eq!(j.remaining(), (0, 0));
    serde_json::from_slice(&j.checkpoint()?).map_err(|e| e.to_string())
}

#[test]
fn suspend_then_rebuild_only_the_stress_law() {
    trace().unwrap();
}
