//! Admission: criteria pinned BEFORE evaluation; a permissive threshold chosen
//! afterwards cannot be accepted. Inert: in-memory CAS store, fake host.
#![cfg(not(target_arch = "wasm32"))]

use std::{
    cell::{Cell, RefCell},
    collections::{BTreeMap, BTreeSet},
    convert::Infallible,
};

use futures::executor::block_on;
use this_harness::{
    durable::{RecoveryKey, RecoveryStore},
    persistent_admission::*,
    persistent_eval::{self as eval, Check, Criterion, PersistentEval, Subject, Trace, digest},
};

#[derive(Default)]
struct Mem(RefCell<BTreeMap<String, (u64, Vec<u8>)>>);
fn k(key: &RecoveryKey) -> String {
    serde_json::to_string(key).unwrap()
}
#[async_trait::async_trait(?Send)]
impl RecoveryStore for Mem {
    type Error = Infallible;
    async fn load(&self, key: &RecoveryKey) -> Result<Option<Vec<u8>>, Infallible> {
        Ok(self.0.borrow().get(&k(key)).map(|(_, b)| b.clone()))
    }
    async fn compare_and_swap(
        &self,
        key: &RecoveryKey,
        expected: Option<u64>,
        new: u64,
        rec: &[u8],
    ) -> Result<bool, Infallible> {
        let mut m = self.0.borrow_mut();
        if m.get(&k(key)).map(|(r, _)| *r) != expected {
            return Ok(false);
        }
        m.insert(k(key), (new, rec.to_vec()));
        Ok(true)
    }
}

/// Fake authenticated host: the test switches who is calling.
struct Host {
    caller: RefCell<Option<OpaqueId>>,
    evaluators: RefCell<BTreeSet<String>>,
    n: Cell<u32>,
}
impl AdmissionHost for Host {
    fn caller(&self) -> Option<OpaqueId> {
        self.caller.borrow().clone()
    }
    fn attested_evaluator(&self, who: &OpaqueId) -> bool {
        self.evaluators.borrow().contains(who.as_str())
    }
    fn issue_id(&self) -> OpaqueId {
        self.n.set(self.n.get() + 1);
        OpaqueId::parse(&format!("adm-7f3c9a21e0b4-{:04}", self.n.get())).unwrap()
    }
}

fn id(s: &str) -> OpaqueId {
    OpaqueId::parse(s).unwrap()
}
const PROPOSER: &str = "principal-0001-proposer";
const REVIEWER: &str = "principal-0002-reviewer";
const OUTSIDER: &str = "principal-0003-outsider";

fn host() -> Host {
    Host {
        caller: RefCell::new(Some(id(PROPOSER))),
        evaluators: RefCell::new([REVIEWER.to_string()].into()),
        n: Cell::new(0),
    }
}
fn as_(h: &Host, who: &str) {
    *h.caller.borrow_mut() = Some(id(who));
}
fn trace(run: &str, tokens: u64) -> Trace {
    Trace::new(
        run,
        "done",
        [("tokens".into(), tokens)],
        vec![digest(run.as_bytes())],
    )
    .unwrap()
}
fn budget(bound: u64) -> Vec<Criterion> {
    vec![Criterion {
        id: "budget".into(),
        check: Check::AtMost {
            metric: "tokens".into(),
            bound,
        },
        min_evidence: 1,
    }]
}
fn strict() -> PinnedCriteria {
    PinnedCriteria {
        version: 1,
        criteria: budget(100),
    }
}

// ---- the gap, measured on the current API (6da60fef) -------------------

#[test]
fn gap_current_api_promotes_on_a_threshold_chosen_after_the_trace() {
    let s = Mem::default();
    let p = PersistentEval::new(&s, "owner", "ws").unwrap();
    let base = trace("base", 500);
    let cand = trace("cand", 400); // fails the intended bound of 100
    let imp = eval::Improvement::propose("agent", &base, &digest(b"patch")).unwrap();
    block_on(p.save_trace(&base)).unwrap();
    block_on(p.save_trace(&cand)).unwrap();
    block_on(p.propose(&imp)).unwrap();
    // same criterion id, permissive bound picked after seeing 400
    let lax = eval::evaluate(
        Subject::Improvement(imp.id.clone()),
        &cand,
        &budget(1000),
        "anyone",
    )
    .unwrap();
    block_on(p.save_evaluation(&lax)).unwrap();
    let got = block_on(p.decide(&imp.id, &lax.id)).unwrap();
    assert!(
        matches!(got.status, eval::Status::Promoted { .. }),
        "gap present on 6da60fef"
    );
    // and the receipt cannot tell: only (id, verdict) is stored
    assert_eq!(
        lax.body.verdicts,
        vec![("budget".into(), eval::Verdict::Pass)]
    );
}

// ---- the proposed policy --------------------------------------------

struct World {
    s: Mem,
    h: Host,
}
fn world() -> World {
    World {
        s: Mem::default(),
        h: host(),
    }
}

#[test]
fn pinned_criteria_reject_a_permissive_evaluation_made_afterwards() {
    let w = world();
    let p = PersistentEval::new(&w.s, "owner", "ws").unwrap();
    let l = AdmissionLedger::new(&w.s, &p, &w.h, "owner", "ws");
    let adm = block_on(l.propose(&trace("base", 500), &digest(b"patch"), strict())).unwrap();
    let pin_before = block_on(l.pin(&adm)).unwrap();
    let cand = trace("cand", 400);
    block_on(p.save_trace(&cand)).unwrap();
    // a reviewer (attested) builds a lax evaluation by hand, same criterion id
    let imp = block_on(p.load_improvement(&improvement_of(&w.s, &adm))).unwrap();
    let lax = eval::evaluate(
        Subject::Improvement(imp.id.clone()),
        &cand,
        &budget(1000),
        REVIEWER,
    )
    .unwrap();
    block_on(p.save_evaluation(&lax)).unwrap();
    assert_eq!(
        block_on(l.decide(&adm, &lax.id)),
        Err(AdmissionError::CriteriaMismatch)
    );
    assert_eq!(
        block_on(p.load_improvement(&imp.id)).unwrap().status,
        eval::Status::Proposed
    );
    // the honest evaluation through the ledger fails, and rejects
    as_(&w.h, REVIEWER);
    let honest = block_on(l.evaluate(&adm, &cand.id)).unwrap();
    assert!(matches!(
        block_on(l.decide(&adm, &honest)).unwrap(),
        eval::Status::Rejected { .. }
    ));
    // and the lax one still cannot overturn it
    assert!(block_on(l.decide(&adm, &lax.id)).is_err());
    assert_eq!(block_on(l.pin(&adm)).unwrap(), pin_before);
}

#[test]
fn a_candidate_that_meets_the_pinned_criteria_is_promoted() {
    let w = world();
    let p = PersistentEval::new(&w.s, "owner", "ws").unwrap();
    let l = AdmissionLedger::new(&w.s, &p, &w.h, "owner", "ws");
    let adm = block_on(l.propose(&trace("base", 500), &digest(b"patch"), strict())).unwrap();
    let cand = trace("cand", 50);
    block_on(p.save_trace(&cand)).unwrap();
    as_(&w.h, REVIEWER);
    let e = block_on(l.evaluate(&adm, &cand.id)).unwrap();
    assert!(matches!(
        block_on(l.decide(&adm, &e)).unwrap(),
        eval::Status::Promoted { .. }
    ));
}

#[test]
fn evaluator_identity_comes_from_the_host_and_is_reattested() {
    let w = world();
    let p = PersistentEval::new(&w.s, "owner", "ws").unwrap();
    let l = AdmissionLedger::new(&w.s, &p, &w.h, "owner", "ws");
    let adm = block_on(l.propose(&trace("base", 500), &digest(b"patch"), strict())).unwrap();
    let cand = trace("cand", 50);
    block_on(p.save_trace(&cand)).unwrap();
    // proposer cannot evaluate its own proposal, even if it is an attested evaluator
    w.h.evaluators.borrow_mut().insert(PROPOSER.into());
    assert_eq!(
        block_on(l.evaluate(&adm, &cand.id)),
        Err(AdmissionError::SelfEvaluation)
    );
    w.h.evaluators.borrow_mut().remove(PROPOSER);
    // a non-attested caller cannot evaluate
    as_(&w.h, OUTSIDER);
    assert_eq!(
        block_on(l.evaluate(&adm, &cand.id)),
        Err(AdmissionError::NotAttested)
    );
    // attestation is checked again at decision time: revoked before decide → refused
    as_(&w.h, REVIEWER);
    let e = block_on(l.evaluate(&adm, &cand.id)).unwrap();
    w.h.evaluators.borrow_mut().clear();
    assert_eq!(
        block_on(l.decide(&adm, &e)),
        Err(AdmissionError::NotAttested)
    );
    // a label that is not an opaque id is never attested
    let imp = improvement_of(&w.s, &adm);
    let free = eval::evaluate(
        Subject::Improvement(imp),
        &cand,
        &strict().criteria,
        "reviewer",
    )
    .unwrap();
    block_on(p.save_evaluation(&free)).unwrap();
    assert_eq!(
        block_on(l.decide(&adm, &free.id)),
        Err(AdmissionError::NotAttested)
    );
    // no authenticated caller: nothing is proposed
    *w.h.caller.borrow_mut() = None;
    assert_eq!(
        block_on(l.propose(&trace("b2", 1), &digest(b"x"), strict())),
        Err(AdmissionError::Unauthenticated)
    );
}

#[test]
fn pinned_admission_cannot_be_rewritten_or_tampered() {
    let w = world();
    let p = PersistentEval::new(&w.s, "owner", "ws").unwrap();
    let l = AdmissionLedger::new(&w.s, &p, &w.h, "owner", "ws");
    let adm = block_on(l.propose(&trace("base", 500), &digest(b"patch"), strict())).unwrap();
    // overwrite the stored criteria with a lax bound, keeping the old pin
    let key = admission_key(&adm);
    let (rev, bytes) = w.s.0.borrow().get(&k(&key)).cloned().unwrap();
    let mut v: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    v["value"]["criteria"]["criteria"][0]["check"]["bound"] = 1000.into();
    w.s.0
        .borrow_mut()
        .insert(k(&key), (rev, serde_json::to_vec(&v).unwrap()));
    assert_eq!(block_on(l.pin(&adm)), Err(AdmissionError::Corrupt));
    // re-pin with the lax bound AND a matching pin: revision must stay 1 and
    // a second write through the CAS is impossible
    assert!(!block_on(w.s.compare_and_swap(&key, None, 1, b"{}")).unwrap());
    // empty criteria prove nothing and are refused at pin time
    let empty = PinnedCriteria {
        version: 1,
        criteria: vec![],
    };
    assert!(matches!(
        block_on(l.propose(&trace("b3", 1), &digest(b"y"), empty)),
        Err(AdmissionError::Invalid(_))
    ));
    // a version bump is a different pin
    assert_ne!(
        strict().pin(),
        PinnedCriteria {
            version: 2,
            ..strict()
        }
        .pin()
    );
}

#[test]
fn ids_handed_out_are_opaque() {
    let w = world();
    let p = PersistentEval::new(&w.s, "owner", "ws").unwrap();
    let l = AdmissionLedger::new(&w.s, &p, &w.h, "owner", "ws");
    let adm = block_on(l.propose(&trace("base", 500), &digest(b"patch"), strict())).unwrap();
    assert_ne!(adm.as_str(), improvement_of(&w.s, &adm));
    assert!(OpaqueId::parse("Has Spaces And Caps").is_none());
    assert!(OpaqueId::parse("short").is_none());
}

fn admission_key(adm: &OpaqueId) -> RecoveryKey {
    RecoveryKey {
        principal: "owner".into(),
        scope: "ws".into(),
        conversation: format!("peval-admission/{}", adm.as_str()),
    }
}
fn improvement_of(s: &Mem, adm: &OpaqueId) -> String {
    let bytes = s.0.borrow().get(&k(&admission_key(adm))).unwrap().1.clone();
    let v: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    v["value"]["improvement"].as_str().unwrap().to_string()
}
