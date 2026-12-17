//! Persistent traces / evaluations / improvements, against a fake store.
#![cfg(not(target_arch = "wasm32"))]

use std::{cell::RefCell, collections::HashMap};

use futures::executor::block_on;

use this_harness::durable::{RECOVERY_FORMAT, RecoveryKey, RecoveryStore};
use this_harness::persistent_eval::*;

#[derive(Default)]
struct Mem(RefCell<HashMap<String, (u64, Vec<u8>)>>);

fn kk(k: &RecoveryKey) -> String {
    format!("{k:?}")
}

#[async_trait::async_trait(?Send)]
impl RecoveryStore for Mem {
    type Error = ();
    async fn load(&self, k: &RecoveryKey) -> Result<Option<Vec<u8>>, ()> {
        Ok(self.0.borrow().get(&kk(k)).map(|(_, b)| b.clone()))
    }
    async fn compare_and_swap(
        &self,
        k: &RecoveryKey,
        expected: Option<u64>,
        new: u64,
        rec: &[u8],
    ) -> Result<bool, ()> {
        let mut m = self.0.borrow_mut();
        if m.get(&kk(k)).map(|(r, _)| *r) != expected {
            return Ok(false);
        }
        m.insert(kk(k), (new, rec.to_vec()));
        Ok(true)
    }
}

fn stored(key: &RecoveryKey, revision: u64, value: &impl serde::Serialize) -> Vec<u8> {
    serde_json::to_vec(&serde_json::json!({
        "format": RECOVERY_FORMAT,
        "kind": "persistent-eval-v1",
        "key": key,
        "revision": revision,
        "value": value,
    }))
    .unwrap()
}

fn trace(run: &str, tokens: u64, ev: usize) -> Trace {
    Trace::new(
        run,
        "done",
        [("tokens".to_string(), tokens)],
        (0..ev)
            .map(|i| digest(format!("{run}{i}").as_bytes()))
            .collect(),
    )
    .unwrap()
}

fn crit(min_evidence: u64) -> Vec<Criterion> {
    vec![Criterion {
        id: "budget".into(),
        check: Check::AtMost {
            metric: "tokens".into(),
            bound: 100,
        },
        min_evidence,
    }]
}

#[test]
fn trace_roundtrips_and_is_write_once_idempotent() {
    let s = Mem::default();
    let p = PersistentEval::new(&s, "owner", "ws").unwrap();
    let t = trace("run1", 50, 1);
    block_on(p.save_trace(&t)).unwrap();
    block_on(p.save_trace(&t)).unwrap();
    assert_eq!(block_on(p.load_trace(&t.id)).unwrap(), t);
    assert!(matches!(
        block_on(p.load_trace(&digest(b"x"))),
        Err(EvalError::Missing)
    ));
}

#[test]
fn free_text_and_bad_digests_are_refused() {
    assert!(Trace::new("run with spaces and a secret", "done", [], vec![]).is_err());
    assert!(Trace::new("r", "done", [("sk-secret value".into(), 1)], vec![]).is_err());
    assert!(Trace::new("r", "done", [], vec!["not-a-digest".into()]).is_err());
    assert!(Trace::new("r", "done", [], vec![digest(b"x").to_uppercase()]).is_err());
}

#[test]
fn tampered_record_is_corrupt_not_trusted() {
    let s = Mem::default();
    let p = PersistentEval::new(&s, "owner", "ws").unwrap();
    let t = trace("run1", 50, 1);
    block_on(p.save_trace(&t)).unwrap();
    let k = RecoveryKey {
        principal: "owner".into(),
        scope: "ws".into(),
        conversation: format!("peval/trace/{}", t.id),
    };
    let mut forged = t.clone();
    forged.body.metrics.insert("tokens".into(), 1);
    let bytes = stored(&k, 1, &forged);
    s.0.borrow_mut().insert(kk(&k), (1, bytes));
    assert!(matches!(
        block_on(p.load_trace(&t.id)),
        Err(EvalError::Corrupt)
    ));
}

#[test]
fn different_content_under_an_existing_key_conflicts() {
    let s = Mem::default();
    let p = PersistentEval::new(&s, "owner", "ws").unwrap();
    let t = trace("run1", 50, 1);
    block_on(p.save_trace(&t)).unwrap();
    let other = trace("run2", 60, 1);
    let k = RecoveryKey {
        principal: "owner".into(),
        scope: "ws".into(),
        conversation: format!("peval/trace/{}", other.id),
    };
    let squatter = stored(&k, 1, &t);
    s.0.borrow_mut().insert(kk(&k), (1, squatter));
    assert!(matches!(
        block_on(p.save_trace(&other)),
        Err(EvalError::Conflict)
    ));
}

#[test]
fn scopes_are_isolated() {
    let s = Mem::default();
    let a = PersistentEval::new(&s, "alice", "ws").unwrap();
    let b = PersistentEval::new(&s, "bob", "ws").unwrap();
    let t = trace("run1", 50, 1);
    block_on(a.save_trace(&t)).unwrap();
    assert!(matches!(
        block_on(b.load_trace(&t.id)),
        Err(EvalError::Missing)
    ));
}

#[test]
fn verdicts_pass_fail_and_absence_of_proof() {
    let t = trace("r", 50, 1);
    let sub = Subject::Trace(t.id.clone());
    assert_eq!(
        evaluate(sub.clone(), &t, &crit(1), "ev")
            .unwrap()
            .body
            .overall,
        Overall::Pass
    );
    let over = trace("r2", 500, 1);
    assert_eq!(
        evaluate(sub.clone(), &over, &crit(1), "ev")
            .unwrap()
            .body
            .overall,
        Overall::Fail
    );
    // no evidence digest although required: NOT a pass
    let bare = trace("r3", 50, 0);
    let e = evaluate(sub.clone(), &bare, &crit(1), "ev").unwrap();
    assert_eq!(e.body.overall, Overall::Inconclusive);
    assert_eq!(e.body.verdicts[0].1, Verdict::NoEvidence);
    // metric absent: NOT a pass
    let nometric = Trace::new("r4", "done", [], vec![]).unwrap();
    assert_eq!(
        evaluate(sub.clone(), &nometric, &crit(0), "ev")
            .unwrap()
            .body
            .overall,
        Overall::Inconclusive
    );
    // nothing checked proves nothing
    assert_eq!(
        evaluate(sub, &t, &[], "ev").unwrap().body.overall,
        Overall::Inconclusive
    );
}

struct Fixture {
    s: Mem,
    base: Trace,
    cand: Trace,
    imp: Improvement,
}

fn fixture() -> Fixture {
    let base = trace("base", 500, 1);
    let cand = trace("cand", 50, 1);
    let imp = Improvement::propose("agent", &base, &digest(b"patch")).unwrap();
    Fixture {
        s: Mem::default(),
        base,
        cand,
        imp,
    }
}

fn setup(f: &Fixture, evaluator: &str, t: &Trace, c: &[Criterion]) -> (String, String) {
    let p = PersistentEval::new(&f.s, "owner", "ws").unwrap();
    block_on(p.save_trace(&f.base)).unwrap();
    block_on(p.save_trace(&f.cand)).unwrap();
    block_on(p.propose(&f.imp)).unwrap();
    let e = evaluate(Subject::Improvement(f.imp.id.clone()), t, c, evaluator).unwrap();
    block_on(p.save_evaluation(&e)).unwrap();
    (f.imp.id.clone(), e.id)
}

#[test]
fn independent_passing_evaluation_promotes() {
    let f = fixture();
    let (i, e) = setup(&f, "reviewer", &f.cand, &crit(1));
    let p = PersistentEval::new(&f.s, "owner", "ws").unwrap();
    let got = block_on(p.decide(&i, &e)).unwrap();
    assert_eq!(
        got.status,
        Status::Promoted {
            evaluation: e.clone()
        }
    );
    assert_eq!(block_on(p.load_improvement(&i)).unwrap().status, got.status);
    // decided once: a second decision is refused
    assert!(matches!(
        block_on(p.decide(&i, &e)),
        Err(EvalError::NotPromotable(_))
    ));
}

#[test]
fn self_evaluation_is_refused() {
    let f = fixture();
    let (i, e) = setup(&f, "agent", &f.cand, &crit(1));
    let p = PersistentEval::new(&f.s, "owner", "ws").unwrap();
    assert!(matches!(
        block_on(p.decide(&i, &e)),
        Err(EvalError::NotPromotable("evaluator is the proposer"))
    ));
    assert_eq!(
        block_on(p.load_improvement(&i)).unwrap().status,
        Status::Proposed
    );
}

#[test]
fn inconclusive_or_missing_evidence_never_promotes() {
    let f = fixture();
    let bare = trace("bare", 50, 0);
    let (i, e) = {
        let p = PersistentEval::new(&f.s, "owner", "ws").unwrap();
        block_on(p.save_trace(&bare)).unwrap();
        setup(&f, "reviewer", &bare, &crit(1))
    };
    let p = PersistentEval::new(&f.s, "owner", "ws").unwrap();
    assert!(matches!(
        block_on(p.decide(&i, &e)),
        Err(EvalError::NotPromotable(_))
    ));
    assert_eq!(
        block_on(p.load_improvement(&i)).unwrap().status,
        Status::Proposed
    );
}

#[test]
fn failing_evaluation_rejects() {
    let f = fixture();
    // criteria that the candidate fails
    let c = vec![Criterion {
        id: "tight".into(),
        check: Check::AtMost {
            metric: "tokens".into(),
            bound: 1,
        },
        min_evidence: 0,
    }];
    let (i, e) = setup(&f, "reviewer", &f.cand, &c);
    let p = PersistentEval::new(&f.s, "owner", "ws").unwrap();
    assert!(matches!(
        block_on(p.decide(&i, &e)).unwrap().status,
        Status::Rejected { .. }
    ));
}

#[test]
fn evaluation_of_another_subject_or_motivating_trace_is_refused() {
    let f = fixture();
    let p = PersistentEval::new(&f.s, "owner", "ws").unwrap();
    block_on(p.save_trace(&f.base)).unwrap();
    block_on(p.save_trace(&f.cand)).unwrap();
    block_on(p.propose(&f.imp)).unwrap();
    // evaluation about a trace, not the improvement
    let wrong = evaluate(
        Subject::Trace(f.cand.id.clone()),
        &f.cand,
        &crit(1),
        "reviewer",
    )
    .unwrap();
    block_on(p.save_evaluation(&wrong)).unwrap();
    assert!(matches!(
        block_on(p.decide(&f.imp.id, &wrong.id)),
        Err(EvalError::NotPromotable(_))
    ));
    // evaluation measured on the very trace that motivated the proposal
    let lax = vec![Criterion {
        id: "any".into(),
        check: Check::OutcomeIs {
            outcome: "done".into(),
        },
        min_evidence: 0,
    }];
    let circ = evaluate(
        Subject::Improvement(f.imp.id.clone()),
        &f.base,
        &lax,
        "reviewer",
    )
    .unwrap();
    block_on(p.save_evaluation(&circ)).unwrap();
    assert!(matches!(
        block_on(p.decide(&f.imp.id, &circ.id)),
        Err(EvalError::NotPromotable(_))
    ));
}

#[test]
fn evaluation_whose_trace_was_never_stored_is_refused() {
    let f = fixture();
    let p = PersistentEval::new(&f.s, "owner", "ws").unwrap();
    block_on(p.save_trace(&f.base)).unwrap();
    block_on(p.propose(&f.imp)).unwrap();
    let e = evaluate(
        Subject::Improvement(f.imp.id.clone()),
        &f.cand,
        &crit(1),
        "reviewer",
    )
    .unwrap();
    block_on(p.save_evaluation(&e)).unwrap();
    assert!(matches!(
        block_on(p.decide(&f.imp.id, &e.id)),
        Err(EvalError::Missing)
    ));
}

#[test]
fn lost_race_does_not_overwrite() {
    let f = fixture();
    let (i, e) = setup(&f, "reviewer", &f.cand, &crit(1));
    let p = PersistentEval::new(&f.s, "owner", "ws").unwrap();
    // a concurrent decider moves the revision between read and write
    let k = RecoveryKey {
        principal: "owner".into(),
        scope: "ws".into(),
        conversation: format!("peval/improvement/{i}"),
    };
    let (rev, bytes) = f.s.0.borrow().get(&kk(&k)).cloned().unwrap();
    f.s.0.borrow_mut().insert(kk(&k), (rev + 1, bytes));
    // the record moved under us: our CAS (expected = revision read) loses
    assert!(matches!(
        block_on(p.decide(&i, &e)),
        Err(EvalError::Conflict)
    ));
    let stored = f.s.0.borrow().get(&kk(&k)).cloned().unwrap();
    assert_eq!(stored.0, rev + 1);
    assert!(String::from_utf8(stored.1).unwrap().contains("proposed"));
}

#[test]
fn envelope_checks_kind_scope_and_revision_even_with_a_permissive_store() {
    let store = Mem::default();
    let access = PersistentEval::new(&store, "owner", "ws").unwrap();
    let receipt = trace("run", 30, 1);
    let key = RecoveryKey {
        principal: "owner".into(),
        scope: "ws".into(),
        conversation: format!("peval/trace/{}", receipt.id),
    };
    let valid: serde_json::Value = serde_json::from_slice(&stored(&key, 1, &receipt)).unwrap();
    for (field, value) in [
        ("kind", serde_json::json!("unrelated-record")),
        ("revision", serde_json::json!(0)),
        ("revision", serde_json::json!(2)),
        (
            "key",
            serde_json::json!({"principal":"other", "scope":"ws", "conversation":key.conversation}),
        ),
    ] {
        let mut record = valid.clone();
        record[field] = value;
        let bytes = serde_json::to_vec(&record).unwrap();
        store.0.borrow_mut().insert(kk(&key), (1, bytes));
        assert!(
            matches!(
                block_on(access.load_trace(&receipt.id)),
                Err(EvalError::Corrupt)
            ),
            "{field}"
        );
    }
    let mut future = valid;
    future["format"] = serde_json::json!(RECOVERY_FORMAT + 1);
    store
        .0
        .borrow_mut()
        .insert(kk(&key), (1, serde_json::to_vec(&future).unwrap()));
    assert_eq!(
        block_on(access.load_trace(&receipt.id)),
        Err(EvalError::UnsupportedFormat(RECOVERY_FORMAT + 1))
    );
}
