use serde_json::json;
use std::{
    cell::Cell,
    future::Future,
    path::PathBuf,
    pin::pin,
    task::{Context, Poll, Waker},
};
use this_harness::constraint_proof::{Cnf, CnfTrialTool, Producer, Witness};
use this_harness::{ToolCall, Toolbox};
struct HostFixture(Witness, Cell<u32>);
impl Producer for HostFixture {
    fn propose(&self, _: &Cnf, _: u32) -> Witness {
        self.1.set(self.1.get() + 1);
        self.0.clone()
    }
}
fn now<F: Future>(f: F) -> F::Output {
    let mut p = pin!(f);
    match p.as_mut().poll(&mut Context::from_waker(Waker::noop())) {
        Poll::Ready(v) => v,
        Poll::Pending => panic!("pure check unexpectedly deferred"),
    }
}
fn base() -> PathBuf {
    PathBuf::from(std::env::var_os("THIS_ANATOMIE_PROOF_FIXTURES").unwrap())
}
fn nums(l: &str) -> Vec<i32> {
    let mut a: Vec<_> = l.split_whitespace().map(|x| x.parse().unwrap()).collect();
    assert_eq!(a.pop(), Some(0));
    assert!(!a.contains(&0));
    a
}
fn cnf(n: &str) -> Cnf {
    let b = std::fs::read_to_string(base().join(format!("{n}.cnf"))).unwrap();
    let mut it = b.lines();
    let vars = it
        .next()
        .unwrap()
        .split_whitespace()
        .nth(2)
        .unwrap()
        .parse()
        .unwrap();
    Cnf {
        vars,
        clauses: it.map(nums).collect(),
    }
}
fn proof(n: &str) -> Witness {
    let b = std::fs::read_to_string(base().join(format!("{n}.rup"))).unwrap();
    Witness::RupAdditionsV1(b.lines().map(nums).collect())
}
fn call(tool: &impl Toolbox, name: &str, args: serde_json::Value) -> this_harness::Outcome {
    now(tool.call(&ToolCall {
        id: "anatomy-test".into(),
        name: name.into(),
        arguments: args,
    }))
}
fn tool(n: &str, w: Witness, b: u32) -> CnfTrialTool<HostFixture> {
    CnfTrialTool::from_host(cnf(n), b, HostFixture(w, Cell::new(0)))
}
#[test]
#[ignore = "opt-in: requires archived Anatomy proof fixtures"]
fn anatomy_proofs_pass_or_refuse_at_real_toolbox_boundary() {
    let name = "check_inert_cnf";
    for n in [
        "une-place-fermee",
        "epaisseur-accrue",
        "optimal-strictly-better",
    ] {
        let t = tool(n, proof(n), 20000);
        assert_eq!(t.specs()[0].name, name);
        let r = call(&t, name, json!({}));
        assert!(r.refused.is_none() && r.failed.is_none() && r.text.starts_with("UNSAT"));
    }
    let mut m = vec![false; 64];
    for (i, s) in [7, 0, 1, 2, 3, 4, 5, 6].into_iter().enumerate() {
        m[8 * i + s] = true;
    }
    let r = call(
        &tool("resserre", Witness::Model(m.clone()), 20000),
        name,
        json!({}),
    );
    assert!(r.refused.is_none() && r.text.starts_with("SAT:"));
    m[7] = false;
    assert!(
        call(&tool("resserre", Witness::Model(m), 20000), name, json!({}))
            .refused
            .is_some()
    );
    let t = tool(
        "optimal-attainable",
        proof("optimal-strictly-better"),
        20000,
    );
    assert!(call(&t, name, json!({})).refused.is_some());
    let t = tool(
        "optimal-strictly-better",
        Witness::RupAdditionsV1(vec![]),
        20000,
    );
    assert!(call(&t, name, json!({})).refused.is_some());
    let t = tool(
        "optimal-strictly-better",
        proof("optimal-strictly-better"),
        0,
    );
    assert!(call(&t, name, json!({})).refused.is_some());
    let t = tool(
        "optimal-strictly-better",
        proof("optimal-strictly-better"),
        20000,
    );
    assert!(call(&t, name, json!({"formula":[] } )).refused.is_some());
    assert!(call(&t, "other", json!({})).refused.is_some());
}
