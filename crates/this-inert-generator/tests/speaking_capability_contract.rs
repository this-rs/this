//! Public, bounded diagnostic of a proposed qualification contract, not a language model.
//! Historical receipts remain scoped to their exact revisions. Unknown is not failure.
use serde_json::{Value, json};
use this_inert_generator::descent::{self, Below, Limits, Question, Scales};
use this_inert_generator::resolve::{self, Query, Rule, Theory};

const N: usize = 11;
const LEAVES: usize = 8;
const NAMES: [&str; N] = [
    "diagnostics_available",
    "reported_d16_pass",
    "reported_voice_holdout_pass",
    "new_dialogue_holdout_pass",
    "new_voice_holdout_pass",
    "emitted_pcm_bound",
    "articulation_clock_bound",
    "new_auditory_calibration_pass",
    "text_ready",
    "voice_ready",
    "speaking_ready",
];
// Definition of a PROPOSED admission contract, not discovered physical laws.
// Historical D16/voice observations are separate leaves, not prerequisites for a new revision.
const EDGES: &[(usize, usize)] = &[
    (8, 3),
    (9, 0),
    (9, 4),
    (9, 5),
    (9, 6),
    (9, 7),
    (10, 8),
    (10, 9),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum State {
    Pass,
    Fail,
    Unknown,
}
use State::{Fail, Pass, Unknown};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Receipt {
    leaf: usize,
    revision: &'static str,
    locator: &'static str,
    observed: State,
}
// Reported public CI/test evidence, not a retrieval or authentication mechanism.
// Admission binds to this exact frozen manifest. It cannot certify new reports.
const RECEIPTS: [Receipt; 3] = [
    Receipt {
        leaf: 0,
        revision: "531c31e2db17e2090bb3478931872ec7d465ae24",
        locator: "actions/runs/53130217479; native 19; native/wasm parity",
        observed: Pass,
    },
    Receipt {
        leaf: 1,
        revision: "bdd00f2c380ddf76fe810a741ffaa086c76dbd71",
        locator: "pull/710; frozen D16 9/82, zero full dialogues",
        observed: Fail,
    },
    Receipt {
        leaf: 2,
        revision: "c73b663af0ad41da133e3fa07c19af54a6e5b3b2",
        locator: "pull/711; heldout 0/6 exact, negative voice report",
        observed: Fail,
    },
];

fn admit(edges: &[(usize, usize)], receipts: &[Receipt]) -> Result<[State; LEAVES], &'static str> {
    if edges != EDGES || receipts != RECEIPTS {
        return Err("unreviewed contract or receipt manifest");
    }
    let mut facts = [Unknown; LEAVES];
    for receipt in receipts {
        facts[receipt.leaf] = receipt.observed;
    }
    Ok(facts)
}

fn answer(facts: &[State; LEAVES], edges: &[(usize, usize)]) -> (Vec<State>, Value) {
    let mut t = Theory::new();
    let lits: Vec<_> = NAMES.iter().map(|name| t.claim(name).unwrap()).collect();
    for (i, state) in facts.iter().enumerate() {
        match state {
            Pass => t.known(lits[i]).unwrap(),
            Fail => t.known(!lits[i]).unwrap(),
            Unknown => continue,
        };
    }
    for i in LEAVES..N {
        let deps: Vec<_> = edges
            .iter()
            .filter(|(parent, _)| *parent == i)
            .map(|(_, child)| lits[*child])
            .collect();
        assert!(!deps.is_empty());
        t.rule(Rule::when(deps.iter().copied()).then([lits[i]]))
            .unwrap();
        for dep in deps {
            t.implies(lits[i], dep).unwrap();
        }
    }
    let q = Query {
        why: lits,
        ..Query::default()
    };
    let a = t.resolve(&q, resolve::Limits::DEFAULT);
    assert!(a.matches_theory(&t) && a.known_holds());
    let j = a.json(&t);
    assert_eq!(j["status"], "consistent");
    let rows = j["why"].as_array().unwrap();
    assert_eq!(rows.len(), N);
    let states = NAMES
        .iter()
        .map(|name| {
            let row = rows.iter().find(|row| row["literal"] == *name).unwrap();
            match row["verdict"].as_str().unwrap() {
                "open" => Unknown,
                "follows" | "ruled_out" => {
                    assert_eq!(row["proved"], true);
                    assert_eq!(row["level"], "certain");
                    if row["verdict"] == "follows" {
                        Pass
                    } else {
                        Fail
                    }
                }
                other => panic!("unsettled: {name}: {other}"),
            }
        })
        .collect();
    (states, j)
}

// Independent truth-table oracle. It does not consume EDGES, resolver answers,
// SAT clauses, or the implementation's dependency traversal.
fn oracle(facts: &[State; LEAVES]) -> Vec<State> {
    let mut yes = [false; N];
    let mut no = [false; N];
    for mask in 0..(1usize << LEAVES) {
        let mut v = [false; N];
        for (i, x) in v[..LEAVES].iter_mut().enumerate() {
            *x = mask & (1 << i) != 0;
        }
        if facts
            .iter()
            .enumerate()
            .any(|(i, s)| (*s == Pass && !v[i]) || (*s == Fail && v[i]))
        {
            continue;
        }
        v[8] = v[3];
        v[9] = v[0] && v[4] && v[5] && v[6] && v[7];
        v[10] = v[8] && v[9];
        for (i, x) in v.iter().enumerate() {
            yes[i] |= *x;
            no[i] |= !*x;
        }
    }
    (0..N)
        .map(|i| match (yes[i], no[i]) {
            (true, false) => Pass,
            (false, true) => Fail,
            (true, true) => Unknown,
            _ => panic!("no completion"),
        })
        .collect()
}

// The candidate measurements are proposed work, not observed capabilities.
// Each covers a distinct, unresolved criterion; costs are illustrative budget units.
const MEASURES: [(&str, usize, i64, i64); 5] = [
    ("heldout_objective_and_multi_act_dialogues", 3, 2, 5),
    ("heldout_voice_intelligibility_and_blind_listening", 4, 3, 4),
    ("real_playback_pcm_capture_and_binding", 5, 1, 3),
    ("same_clip_sample_clock_and_articulation", 6, 1, 2),
    ("auditory_perception_calibration_on_heldout", 7, 2, 1),
];
// Rank possible bundles by a declared utility; it is NOT predicted quality gain.
// The child rejects over-budget bundles, so the real multi-scale descent must
// settle a different root. Every leaf selection is a measurement, not an asserted pass.
struct Plan {
    budget: i64,
    allowed: Vec<usize>,
    winner: Option<usize>,
}
impl Plan {
    fn cost(&self, mask: usize) -> i64 {
        self.allowed
            .iter()
            .filter(|&&i| mask & (1 << i) != 0)
            .map(|&i| MEASURES[i].2)
            .sum()
    }
    fn value(&self, mask: usize) -> i64 {
        self.allowed
            .iter()
            .filter(|&&i| mask & (1 << i) != 0)
            .map(|&i| MEASURES[i].3)
            .sum()
    }
    fn masks(&self) -> Vec<usize> {
        (0..(1 << MEASURES.len()))
            .filter(|mask| {
                (0..MEASURES.len()).all(|i| mask & (1 << i) == 0 || self.allowed.contains(&i))
            })
            .collect()
    }
}
impl Scales for Plan {
    type Part = Option<usize>;
    fn question(&mut self, p: &Self::Part) -> Question {
        if let Some(mask) = p {
            return Question {
                worth: vec![1],
                one_of: vec![if self.cost(*mask) <= self.budget {
                    vec![0]
                } else {
                    vec![]
                }],
                ..Question::default()
            };
        }
        let masks = self.masks();
        let ids: Vec<_> = (0..masks.len() as u32).collect();
        Question {
            worth: masks.iter().map(|&mask| self.value(mask)).collect(),
            one_of: vec![ids.clone()],
            apart: ids
                .iter()
                .flat_map(|&a| ids.iter().filter(move |&&b| b > a).map(move |&b| [a, b]))
                .collect(),
            needs: vec![],
        }
    }
    fn settle(&mut self, p: &Self::Part, taken: &[u32]) -> Vec<Below<Self::Part>> {
        if p.is_some() {
            assert_eq!(taken, [0]);
            return vec![];
        }
        assert_eq!(taken.len(), 1);
        let mask = self.masks()[taken[0] as usize];
        self.winner = Some(mask);
        vec![Below {
            part: Some(mask),
            left: 1,
            because: taken.to_vec(),
        }]
    }
    fn unsettle(&mut self, p: &Self::Part, _: &[u32]) {
        if p.is_none() {
            self.winner = None;
        }
    }
}

#[test]
fn actual_solver_diagnoses_contract_and_refuses_stale_provenance() {
    let facts = admit(EDGES, &RECEIPTS).unwrap();
    let (states, report) = answer(&facts, EDGES);
    assert_eq!(states, oracle(&facts));
    assert_eq!(states[0..3], [Pass, Fail, Fail]);
    assert!(states[3..].iter().all(|s| *s == Unknown));
    // Removing a dependency might make a proof easier but is a rejected contract.
    let mut edges = EDGES.to_vec();
    edges.remove(3);
    assert!(admit(&edges, &RECEIPTS).is_err());
    let mut stale = RECEIPTS;
    stale[0].revision = "old";
    assert!(admit(EDGES, &stale).is_err());
    stale = RECEIPTS;
    stale[2].observed = Pass;
    assert!(admit(EDGES, &stale).is_err());
    assert!(admit(EDGES, &RECEIPTS[0..2]).is_err());
    println!("capability_contract/1 {}", report);
}

#[test]
fn conditional_minimal_witness_and_budgeted_measurement() {
    let facts = admit(EDGES, &RECEIPTS).unwrap();
    // Try all hypothetical PASS/FAIL assignments for the five new criteria.
    // These are simulations of evidence arrival, not facts about any deployed system.
    let mut minimal_pass = usize::MAX;
    let mut admissions = 0;
    for mask in 0..32usize {
        let mut hypothetical = facts;
        for (i, state) in hypothetical[3..].iter_mut().enumerate() {
            *state = if mask & (1 << i) != 0 { Pass } else { Fail };
        }
        let (states, proof) = answer(&hypothetical, EDGES);
        assert_eq!(states, oracle(&hypothetical));
        if states[10] == Pass {
            minimal_pass = minimal_pass.min(mask.count_ones() as usize);
            admissions += 1;
            let grounds = proof["why"]
                .as_array()
                .unwrap()
                .iter()
                .find(|row| row["literal"] == "speaking_ready")
                .unwrap()["from"]
                .as_array()
                .unwrap();
            for name in [NAMES[0], NAMES[3], NAMES[4], NAMES[5], NAMES[6], NAMES[7]] {
                assert!(
                    grounds
                        .iter()
                        .any(|g| g["kind"] == "known" && g["literal"] == name)
                );
            }
        }
    }
    assert_eq!((minimal_pass, admissions), (5, 1));
    for i in 3..LEAVES {
        let mut partial = facts;
        partial[i] = Fail;
        let (states, _) = answer(&partial, EDGES);
        assert_eq!(states, oracle(&partial));
        assert_eq!(states[10], Fail);
        partial[i] = Pass;
        let (states, _) = answer(&partial, EDGES);
        assert_eq!(states, oracle(&partial));
        assert_eq!(states[10], Unknown);
    }
    let (states, _) = answer(&facts, EDGES);
    let allowed: Vec<_> = MEASURES
        .iter()
        .enumerate()
        .filter_map(|(i, m)| (states[m.1] != Pass).then_some(i))
        .collect();
    assert_eq!(allowed.len(), 5);
    // Independent hand-specified costs/utility in the oracle's small combination domain.
    let costs = [2, 3, 1, 1, 2];
    let utility = [5, 4, 3, 2, 1];
    let mut reports = vec![];
    for budget in [0, 1, 2, 3, 5, 9] {
        let best = (0..32usize)
            .filter(|&mask| {
                (0..5)
                    .filter(|&i| mask & (1 << i) != 0)
                    .map(|i| costs[i])
                    .sum::<i64>()
                    <= budget
            })
            .map(|mask| {
                (0..5)
                    .filter(|&i| mask & (1 << i) != 0)
                    .map(|i| utility[i])
                    .sum::<i64>()
            })
            .max()
            .unwrap();
        let mut p = Plan {
            budget,
            allowed: allowed.clone(),
            winner: None,
        };
        let result = descent::descend(
            &mut p,
            vec![Below {
                part: None,
                left: 1,
                because: vec![],
            }],
            Limits {
                steps: 4_000_000,
                parts: 128,
                enough: 1,
                ..Limits::default()
            },
        )
        .unwrap();
        let mask = p.winner.unwrap();
        assert!(p.cost(mask) <= budget);
        assert_eq!(p.value(mask), best);
        assert_eq!(result.scales.len(), 2);
        let root = &result.scales[0];
        assert_eq!((root.worth, root.most, root.proved), (best, best, 1));
        assert!(result.scales.iter().all(|s| s.cut == 0 && s.let_be == 0));
        if budget < 9 {
            assert!(result.returned > 0);
        }
        reports.push(json!({
            "budget_units": budget,
            "selected_measurements": (0..5).filter(|i| mask & (1 << i) != 0).map(|i| MEASURES[i].0).collect::<Vec<_>>(),
            "cost_units": p.cost(mask),
            "declared_utility": best,
            "native_search_steps": result.steps,
            "returned_refusals": result.returned,
        }));
    }
    println!(
        "conditional_measurement_plan/1 {}",
        json!({
            "minimal_new_passes_under_contract": minimal_pass,
            "passing_completions": admissions,
            "plans": reports,
        })
    );
}
