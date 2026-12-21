//! Plan → observation → first deviation → inert proposal, and the variant call
//! contract. Inert: no I/O, no clock. The generator used for variants below is
//! a PROVISIONAL INJECTED stand-in (`provisional:test-injected`): it is not the
//! numeric generator and must be replaced by the extracted shared one.
#![cfg(not(target_arch = "wasm32"))]

use this_harness::persistent_eval as eval;
use this_harness::plan_check::*;

fn rule(exactly: u32) -> Rule {
    Rule {
        rule: RuleRef {
            id: "single_attribution".into(),
            version: 1,
        },
        kind: RuleKind::Attribution { exactly },
    }
}

fn plan(exactly: u32, assignee: &str) -> Plan {
    Plan {
        format: FORMAT,
        id: "p".into(),
        version: 1,
        steps: vec![Step {
            id: "s1".into(),
            assignee: assignee.into(),
            rules: vec![rule(exactly)],
        }],
    }
}

fn ev(id: &str, at: u64, actor: &str, attributes: bool) -> Observed {
    Observed {
        id: id.into(),
        step: "s1".into(),
        at,
        actor: actor.into(),
        attributes,
    }
}

#[test]
fn two_concurrent_events_one_attribution_conforms() {
    let p = plan(1, "a");
    // same tick = concurrent; only e1 claims
    let r = check(
        &p,
        &p.pin(),
        &[ev("e2", 5, "b", false), ev("e1", 5, "a", true)],
    )
    .unwrap();
    assert_eq!(r.status, Status::Conforms);
    assert!(r.first_deviation.is_none() && r.proposal.is_none());
    assert_eq!(r.evaluation.body.overall, eval::Overall::Pass);
    // canonical order, independent of delivery order
    assert_eq!(
        r.facts.iter().map(|f| f.id.as_str()).collect::<Vec<_>>(),
        ["e1", "e2"]
    );
}

#[test]
fn two_attributions_point_at_event_and_versioned_rule() {
    let p = plan(1, "a");
    let r = check(
        &p,
        &p.pin(),
        &[ev("e2", 5, "b", true), ev("e1", 5, "a", true)],
    )
    .unwrap();
    assert_eq!(r.status, Status::Deviates);
    let d = r.first_deviation.clone().unwrap();
    assert_eq!(d.event.as_deref(), Some("e2")); // the second claimant in canonical order
    assert_eq!(
        d.rule,
        RuleRef {
            id: "single_attribution".into(),
            version: 1
        }
    );
    assert_eq!((d.expected, d.observed), (1, 2));
    assert_eq!(r.evaluation.body.overall, eval::Overall::Fail);
}

#[test]
fn incomplete_report_is_not_a_pass() {
    let mut p = plan(1, "a");
    p.steps.push(Step {
        id: "s2".into(),
        assignee: "a".into(),
        rules: vec![rule(1)],
    });
    let r = check(&p, &p.pin(), &[ev("e1", 1, "a", true)]).unwrap();
    assert_eq!(r.status, Status::Incomplete);
    assert_eq!(r.missing_steps, ["s2"]);
    assert_eq!(r.evaluation.body.overall, eval::Overall::Inconclusive);
    // no facts at all: incomplete, not conforming
    let none = check(&p, &p.pin(), &[]).unwrap();
    assert_eq!(none.status, Status::Incomplete);
}

#[test]
fn loosening_the_test_is_refused_and_changes_are_all_listed() {
    let strict = plan(1, "a");
    let pin = strict.pin();
    let lax = plan(2, "a"); // same id and version, permissive rule
    assert_eq!(
        check(
            &lax,
            &pin,
            &[ev("e1", 1, "a", true), ev("e2", 1, "b", true)]
        )
        .unwrap_err(),
        CheckError::PinMismatch
    );
    // the strict plan still catches it
    let r = check(
        &strict,
        &pin,
        &[ev("e1", 1, "a", true), ev("e2", 1, "b", true)],
    )
    .unwrap();
    assert_eq!(r.status, Status::Deviates);
    assert_eq!(lax.diff(&strict), [Change::RulesChanged("s1".into())]);
    // bumping the version does not pass either: the pin is the content
    let mut bumped = lax.clone();
    bumped.version = 2;
    assert_eq!(
        check(&bumped, &pin, &[]).unwrap_err(),
        CheckError::PinMismatch
    );
}

#[test]
fn invalid_facts_are_refused() {
    let p = plan(1, "a");
    let bad = Observed {
        step: "ghost".into(),
        ..ev("e1", 1, "a", true)
    };
    assert!(matches!(
        check(&p, &p.pin(), &[bad]),
        Err(CheckError::InvalidFact(_))
    ));
    let dup = [ev("e1", 1, "a", true), ev("e1", 2, "a", false)];
    assert!(matches!(
        check(&p, &p.pin(), &dup),
        Err(CheckError::InvalidFact(_))
    ));
    let secret = Observed {
        actor: "has a secret value".into(),
        ..ev("e1", 1, "a", true)
    };
    assert!(matches!(
        check(&p, &p.pin(), &[secret]),
        Err(CheckError::InvalidFact(_))
    ));
}

#[test]
fn proposal_is_inert_and_only_becomes_a_proposed_improvement() {
    let p = plan(1, "a");
    let before = p.clone();
    let r = check(
        &p,
        &p.pin(),
        &[ev("e1", 5, "a", true), ev("e2", 5, "b", true)],
    )
    .unwrap();
    let prop = r.proposal.clone().unwrap();
    assert_eq!(prop.applied, Applied::NotApplied);
    assert_eq!(
        prop.suggestion,
        Suggestion::SerializeAttribution { step: "s1".into() }
    );
    assert_eq!(p, before); // criteria untouched
    assert_eq!(r.plan.plan, before);
    let imp = prop.into_improvement("plan_check", &r.trace).unwrap();
    assert_eq!(imp.status, eval::Status::Proposed);
    // proposer cannot promote it itself, and the motivating trace cannot judge it
    let own = eval::evaluate(
        eval::Subject::Improvement(imp.id.clone()),
        &r.trace,
        &[],
        "other",
    )
    .unwrap();
    let mut imp2 = imp.clone();
    assert!(imp2.decide(&own).is_err());
    assert_eq!(imp2.status, eval::Status::Proposed);
}

#[test]
fn graph_export_is_stable_read_only_and_points_at_the_violation() {
    let p = plan(1, "a");
    let r = check(
        &p,
        &p.pin(),
        &[ev("e2", 5, "b", true), ev("e1", 5, "a", true)],
    )
    .unwrap();
    let r2 = check(
        &p,
        &p.pin(),
        &[ev("e1", 5, "a", true), ev("e2", 5, "b", true)],
    )
    .unwrap();
    assert_eq!(r.graph_json(), r2.graph_json()); // delivery order does not matter
    let snapshot = r.clone();
    let g = r.graph_json();
    assert_eq!(r, snapshot);
    assert_eq!(
        g,
        r#"{"format":1,"nodes":[{"id":"event:e1","kind":"event"},{"id":"event:e2","kind":"event"},{"id":"rule:single_attribution:v1","kind":"rule"},{"id":"step:s1","kind":"step"}],"edges":[{"from":"event:e1","to":"step:s1","rel":"observed_in"},{"from":"event:e2","to":"rule:single_attribution:v1","rel":"violates"},{"from":"event:e2","to":"step:s1","rel":"observed_in"},{"from":"step:s1","to":"rule:single_attribution:v1","rel":"governed_by"}]}"#
    );
}

// ---------------------------------------------------------------- variants

/// PROVISIONAL INJECTED generator, test-only. Deterministic in `seed`.
struct Injected(Vec<Plan>);
impl VariantSource for Injected {
    fn provenance(&self) -> &str {
        "provisional:test-injected"
    }
    fn generate(&self, _: &Plan, seed: u64, count: usize) -> Vec<Plan> {
        let mut v = self.0.clone();
        if seed % 2 == 1 {
            v.reverse();
        }
        v.truncate(count);
        v
    }
}

#[test]
fn variants_are_admitted_only_if_criteria_are_frozen() {
    let base = plan(1, "a");
    let mut extra = plan(1, "a");
    extra.steps.push(Step {
        id: "s9".into(),
        assignee: "a".into(),
        rules: vec![rule(1)],
    });
    let src = Injected(vec![
        plan(1, "b"), // new assignee: a real variant
        plan(1, "a"), // identical
        plan(2, "b"), // looser rule smuggled into a variant
        extra,        // step set changed
    ]);
    let got = admit(&base, &src, 0, 10).unwrap();
    assert_eq!(got[0].as_ref().unwrap().steps[0].assignee, "b");
    assert_eq!(got[1], Err(Refusal::Identical));
    assert_eq!(got[2], Err(Refusal::RulesChanged));
    assert_eq!(got[3], Err(Refusal::StepsChanged));
    // count is a bound, not a hint
    assert_eq!(admit(&base, &src, 0, 2).unwrap().len(), 2);
}

#[test]
fn witness_candidate_observation_counter_test() {
    let base = plan(1, "a");
    let cand = admit(&base, &Injected(vec![plan(1, "b")]), 0, 1)
        .unwrap()
        .remove(0)
        .unwrap();
    // inert executor: the assignee acts once, a concurrent bystander does not claim
    let observe = |p: &Plan| {
        let who = p.steps[0].assignee.clone();
        vec![ev("e1", 7, &who, true), ev("e2", 7, "bystander", false)]
    };
    // the paired defect: the bystander claims too
    let defect = |p: &Plan| {
        let who = p.steps[0].assignee.clone();
        vec![ev("e1", 7, &who, true), ev("e2", 7, "bystander", true)]
    };
    let t = trial(&cand, &observe, &defect).unwrap();
    assert_eq!(t.verdict, TrialVerdict::Supported);
    assert_eq!(t.counter.status, Status::Deviates);
    assert_eq!(
        t.counter.first_deviation.unwrap().event.as_deref(),
        Some("e2")
    );

    // a counter-test that cannot fail makes the pass worthless
    let t = trial(&cand, &observe, &observe).unwrap();
    assert_eq!(t.verdict, TrialVerdict::Vacuous);

    // a candidate whose own observation deviates is refuted
    let t = trial(&cand, &defect, &defect).unwrap();
    assert_eq!(t.verdict, TrialVerdict::Refuted);
}
