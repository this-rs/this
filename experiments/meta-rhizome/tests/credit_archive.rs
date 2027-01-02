#![cfg(feature = "obrain")]

use serde_json::{Value, json};
use this_inert_generator::descent::research::{
    Experiment, Factor, Journal, Policy, Sample, Scope, Study, TransferCredit,
};
use this_meta_rhizome::obrain::Archive;

fn probe(context: &str) -> Experiment {
    Experiment {
        factor: 0,
        context: context.into(),
        predictions: vec!["east".into(), "west".into()],
        cost: 1,
    }
}

fn study(id: &str) -> Study {
    Study {
        objective: id.into(),
        revision: 1,
        factors: vec![Factor {
            id: "direction".into(),
            scope: Scope::Unknown,
            models: vec!["direct".into(), "inverse".into()],
        }],
        pool: ["one", "two", "three", "four"].map(probe).to_vec(),
        grafts: vec![],
        policy: Policy::Adaptive,
        lambda: 1,
        units: 4,
        steps: 8_000_000,
        slice: 1_000_000,
    }
}

fn sample(id: &str) -> Sample {
    Sample {
        source: id.into(),
        value: "east".into(),
    }
}

fn donor(id: &str) -> Result<Journal, String> {
    let mut j = Journal::new(study(id))?;
    j.step(|_| sample(&format!("{id}/reading")))?;
    assert!(j.review(probe("external"), sample(&format!("{id}/control")))?);
    Ok(j)
}

#[test]
fn separate_donor_and_target_restart_without_budget_or_approval_inheritance() -> Result<(), String>
{
    let tmp = tempfile::tempdir().map_err(|e| e.to_string())?;
    let source = tmp.path().join("donor");
    let target = tmp.path().join("target");
    let contract = study("new");
    let (prefix, credited, budget) = {
        let d = donor("prior")?;
        Archive::create(&source)?.append(0, &d.checkpoint()?)?;
        let credit = TransferCredit::from_qualified(&[&d])?;
        let mut a = Archive::create(&target)?;
        assert_eq!(a.head_revision()?, 0);
        let mut j = Journal::new(contract.clone())?;
        j.step(|_| sample("local"))?;
        let prefix = j.checkpoint()?;
        assert!(a.append_with_credit(0, &prefix, &credit).is_err());
        a.append(0, &prefix)?;
        assert!(a.resume_with_credit(contract.clone(), &credit).is_err());
        j.step_with_credit(&credit, |_| sample("new-1"))?;
        let credited = j.checkpoint()?;
        assert!(a.append(1, &credited).is_err());
        assert!(a.append_with_credit(0, &credited, &credit).is_err());
        a.append_with_credit(1, &credited, &credit)?;
        (prefix, credited, j.remaining())
    };
    let mut a = Archive::open(&target)?;
    let mut donors = Archive::open(&source)?;
    assert_eq!(a.head_revision()?, 2);
    assert_eq!(a.reopen(1)?, prefix);
    assert_eq!(a.reopen(2)?, credited);
    assert!(a.resume(contract.clone()).is_err());
    let (revision, mut donor) = donors.resume(study("prior"))?;
    let credit = TransferCredit::from_qualified(&[&donor])?;
    let (head, mut j) = a.resume_with_credit(contract.clone(), &credit)?;
    assert_eq!(j.remaining(), budget);
    assert_eq!(j.checkpoint()?, credited);
    assert_eq!(j.qualified(0), None);
    j.step(|_| sample("local-2"))?;
    a.append_with_credit(head, &j.checkpoint()?, &credit)?;
    j.step_with_credit(&credit, |_| sample("new-2"))?;
    a.append_with_credit(head + 1, &j.checkpoint()?, &credit)?;
    let (n, restored) = Archive::open(&target)?.resume_with_credit(contract, &credit)?;
    assert_eq!(n, 4);
    assert_eq!(restored.remaining(), (0, 0));
    assert_eq!(restored.checkpoint()?, j.checkpoint()?);
    donor.revoke(0, "external evidence withdrawn".into())?;
    donors.append(revision, &donor.checkpoint()?)?;
    let (_, current) = Archive::open(&source)?.resume(study("prior"))?;
    assert!(TransferCredit::from_qualified(&[&current]).is_err());
    assert_eq!(a.reopen(2)?, credited);
    Ok(())
}

#[test]
fn a_new_valid_donor_cannot_replace_the_original_even_at_equal_yield() -> Result<(), String> {
    let a = donor("a")?;
    let b = donor("b")?;
    let original = TransferCredit::from_qualified(&[&a])?;
    let replacement = TransferCredit::from_qualified(&[&b])?;
    let contract = study("other");
    let mut store = Archive::temporary()?;
    let mut j = Journal::new(contract.clone())?;
    j.step_with_credit(&original, |_| sample("target-1"))?;
    let first = j.checkpoint()?;
    store.append_with_credit(0, &first, &original)?;
    assert!(
        store
            .resume_with_credit(contract.clone(), &replacement)
            .is_err()
    );
    let mut fork = Journal::new(contract.clone())?;
    fork.step_with_credit(&replacement, |_| sample("target-1"))?;
    fork.step(|_| sample("target-2"))?;
    let next = fork.checkpoint()?;
    Journal::restore_with_credit(contract.clone(), &next, &replacement)?;
    assert!(store.append_with_credit(1, &next, &replacement).is_err());
    let mut rewritten = Journal::new(contract.clone())?;
    rewritten.step_with_credit(&original, |_| sample("other-origin"))?;
    rewritten.step(|_| sample("target-2"))?;
    assert!(
        store
            .append_with_credit(1, &rewritten.checkpoint()?, &original)
            .is_err()
    );
    let mut downgrade = Journal::new(contract)?;
    downgrade.step(|_| sample("target-1"))?;
    downgrade.step(|_| sample("target-2"))?;
    assert!(store.append(1, &downgrade.checkpoint()?).is_err());
    j.step(|_| sample("target-2"))?;
    let next = j.checkpoint()?;
    let mut edited: Value = serde_json::from_slice(&next).unwrap();
    edited["weight"] = json!(1000);
    assert!(
        store
            .append_with_credit(1, &serde_json::to_vec(&edited).unwrap(), &original)
            .is_err()
    );
    for pointer in [
        "/transfer/sources/0",
        "/transfer/steps/0",
        "/events/0/Acquire/alternatives/pool/0/credit/gain",
    ] {
        let mut edited: Value = serde_json::from_slice(&next).unwrap();
        *edited.pointer_mut(pointer).unwrap() = if pointer.contains("sources") {
            json!("untrusted")
        } else {
            json!(1)
        };
        let edited = serde_json::to_vec(&edited).unwrap();
        assert!(store.append_with_credit(1, &edited, &original).is_err());
    }
    assert_eq!(store.head_revision()?, 1);
    assert_eq!(store.reopen(1)?, first);
    store.append_with_credit(1, &next, &original)?;
    Ok(())
}

#[test]
fn unproved_attempts_cannot_retroactively_gain_or_lose_credit() -> Result<(), String> {
    let d = donor("d")?;
    let credit = TransferCredit::from_qualified(&[&d])?;
    let mut s = study("short");
    s.slice = 1;
    s.steps = 8;
    s.factors[0].models = ["a", "b", "c", "d"].map(String::from).to_vec();
    s.pool.truncate(2);
    s.pool[0].predictions = ["a", "a", "b", "b"].map(String::from).to_vec();
    s.pool[1].predictions = ["a", "a", "a", "b"].map(String::from).to_vec();
    let attempts = |steps: &[bool]| -> Result<Vec<u8>, String> {
        let mut j = Journal::new(s.clone())?;
        for applied in steps {
            let result = if *applied {
                j.step_with_credit(&credit, |_| panic!("no certified choice"))
            } else {
                j.step(|_| panic!("no certified choice"))
            };
            assert!(result.is_err());
        }
        j.checkpoint()
    };
    let mut store = Archive::temporary()?;
    store.append(0, &attempts(&[false])?)?;
    // The failed events alone are identical. Only the manifest can
    // distinguish a real opt-in from a retroactive one.
    let retroactive = attempts(&[true, true])?;
    Journal::restore_with_credit(s.clone(), &retroactive, &credit)?;
    assert!(store.append_with_credit(1, &retroactive, &credit).is_err());
    store.append_with_credit(1, &attempts(&[false, true, false])?, &credit)?;
    for pattern in [[false, true, true, true], [false, false, false, true]] {
        let bytes = attempts(&pattern)?;
        Journal::restore_with_credit(s.clone(), &bytes, &credit)?;
        assert!(store.append_with_credit(2, &bytes, &credit).is_err());
    }
    store.append_with_credit(2, &attempts(&[false, true, false, true])?, &credit)?;
    assert_eq!(store.resume_with_credit(s, &credit)?.1.remaining(), (4, 0));
    Ok(())
}
