//! Two independent consumers of exactly the same composition API. No
//! physical fact is inferred from dialogue or vice versa.
use serde_json::{Value, json};
use this_brain::lab_turn;
use this_inert_generator::descent::composition::{
    Conclusion, Observation, Part, Problem, Session, Strategy, Variant,
};
use this_inert_generator::resolve::graph::Standing;
use this_physics::opera::{Campaign, problem};

const BUDGET: u64 = 1_000_000;
const MODES: [Strategy; 3] = [Strategy::Adaptive, Strategy::Exact, Strategy::Cooperative];

fn turn(state: &mut Value, text: &str) -> String {
    let next = lab_turn(&json!({
        "op":"turn", "records": state["records"], "text":text, "input_mode":"text",
        "actual_graph":state["graph"], "require_graph":true, "allow_public_research":false
    }))
    .unwrap();
    let prefix = state["records"].as_array().unwrap();
    let records = next["records"].as_array().unwrap();
    assert_eq!(prefix, &records[..prefix.len()]);
    assert!(records.len() > prefix.len());
    // A turn may record an observation followed by the episode.
    let last = records.last().unwrap();
    assert_eq!(last["body"]["kind"], "episode");
    assert_eq!(last["body"]["input"], text);
    if next["act"].as_str().unwrap().starts_with("grounding_v6_") {
        assert_eq!(records.len(), prefix.len() + 1);
        assert_eq!(
            last["body"]["reading"]["references"],
            next["world"]["references"]
        );
    }
    assert!(next["tool_request"].is_null() && next["avatar_request"].is_null());
    let id = last["digest"].as_str().unwrap().to_owned();
    *state = next;
    id
}

#[test]
fn an_explicit_reference_restricts_a_verified_journal_without_rewriting_it() {
    // The oracle is the identity of the event as recorded before the
    // ambiguous turn. Never use the reader's selected answer as an input.
    for order in [[0, 1], [1, 0]] {
        let mut state = lab_turn(&json!({"op":"inspect","records":[]})).unwrap();
        let mut ids = [String::new(), String::new()];
        for i in order {
            ids[i] = turn(
                &mut state,
                ["La séance est mardi à 10 h.", "Mon cours est jeudi à 17 h."][i],
            );
        }
        let query = turn(&mut state, "Finalement à 18 h.");
        let refs = &state["world"]["references"];
        assert!(refs["selected"].is_null());
        let mut values: Vec<String> = refs["domain"]
            .as_array()
            .unwrap()
            .iter()
            .map(|r| r["target"].as_str().unwrap().to_owned())
            .collect();
        values.sort();
        let mut expected = ids.clone();
        expected.sort();
        assert_eq!(values, expected);
        let revision = state["graph"]["revision"].as_u64().unwrap();
        let p = Problem {
            id: query.clone(),
            revision,
            parts: vec![Part {
                id: format!("event/{query}"),
                revision,
                kind: "journal_event".into(),
                scale: 0,
                inputs: Default::default(),
                options: values
                    .iter()
                    .map(|value| Variant {
                        value: value.clone(),
                        tool: "read_event".into(),
                        cost: 1,
                    })
                    .collect(),
            }],
            ..Problem::default()
        };
        turn(&mut state, "Bonjour !");
        let reply = turn(&mut state, "Le cours.");
        assert_eq!(state["world"]["references"]["selected"]["target"], ids[1]);
        lab_turn(&json!({"op":"inspect","records":state["records"],"actual_graph":state["graph"],"require_graph":true})).unwrap();
        // This is a conditional projection given the named record.
        let clarification = Problem {
            id: reply.clone(),
            revision: state["graph"]["revision"].as_u64().unwrap(),
            parts: p.parts.clone(),
            observations: vec![Observation {
                id: reply,
                revision: state["graph"]["revision"].as_u64().unwrap(),
                standing: Standing::Known,
                rejects: values
                    .iter()
                    .enumerate()
                    .filter(|(_, id)| **id != ids[1])
                    .map(|(i, _)| (0, i))
                    .collect(),
            }],
            ..Problem::default()
        };
        let views = [p, clarification];
        for mode in MODES {
            let mut session = Session::default();
            let open = session.compose(&views[..1], BUDGET, mode).unwrap();
            assert_eq!(
                open.report().conclusion,
                Conclusion::Ambiguous {
                    values: values.clone(),
                    next: None
                }
            );
            let closed = session.compose(&views, BUDGET, mode).unwrap();
            assert_eq!(
                closed.report().conclusion,
                Conclusion::Certain(ids[1].clone())
            );
            assert_eq!(closed.report().plan.as_ref().unwrap().cost, 1);
            assert!(closed.verify(&views, BUDGET));
            assert!(!open.verify(&views, BUDGET));
            assert!(open.verify(&views[..1], BUDGET));
            let reopened = session.compose(&views[..1], BUDGET, mode).unwrap();
            assert_eq!(open.report().conclusion, reopened.report().conclusion);
            assert!(!closed.verify(&views[..1], BUDGET));
        }
    }
}

#[test]
fn shared_detector_readings_are_priced_once_and_keep_the_projection_open() {
    // Accept the physical host's typed problem directly. A second source
    // checkout of the engine would make this handoff fail to type-check.
    for mode in MODES {
        let mut session = Session::default();
        for campaign in [Campaign::Initial, Campaign::Revised] {
            let p: Problem = problem(campaign);
            let original = session.solve_with(&p, BUDGET, mode).unwrap();
            let mut rule = p.clone();
            let observations = std::mem::take(&mut rule.observations);
            let mut views = vec![rule];
            for obs in observations {
                views.push(Problem {
                    id: format!("sensor/{}", obs.id),
                    revision: obs.revision,
                    parts: p.parts.clone(),
                    target: p.target,
                    observations: vec![obs],
                    ..Problem::default()
                });
            }
            // Two readers reference the very same measurement.
            let mut shared = views[1].clone();
            shared.id = "archive".into();
            views.push(shared);
            let joint = session.compose(&views, BUDGET, mode).unwrap();
            let report = joint.report();
            assert!(joint.verify(&views, BUDGET));
            assert_eq!(report.conclusion, original.conclusion);
            assert!(
                matches!(&report.conclusion,Conclusion::Ambiguous { values,.. } if values.len()==3)
            );
            assert_eq!(report.snapshot().observations, p.observations);
            let plan = report.plan.as_ref().unwrap();
            assert!(plan.optimal);
            assert_eq!(plan.cost, 3);
            // Force a pattern penalized by the shared 2011 reading. Its
            // price is three methods plus one discrepancy, in both campaigns.
            let mut forced = views.clone();
            let target = p.target;
            for (j, v) in p.parts[target].options.iter().enumerate() {
                if v.value != "near_zero" {
                    forced[0].forbidden.push(vec![(target, j)]);
                }
            }
            let restricted = session.compose(&forced, BUDGET, mode).unwrap();
            assert!(restricted.verify(&forced, BUDGET));
            let penalty = restricted.report().plan.as_ref().unwrap();
            assert!(penalty.optimal);
            assert_eq!(penalty.cost, 4);
            // The formerly repeated exposure is no longer the same read.
            let old = views.clone();
            views.last_mut().unwrap().observations[0].revision += 1;
            assert!(session.compose(&views, BUDGET, mode).is_err());
            assert!(!joint.verify(&views, BUDGET));
            assert!(joint.verify(&old, BUDGET));
        }
    }
}
