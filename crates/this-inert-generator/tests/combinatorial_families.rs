//! Small labelled examples with independently known, complete answer sets.
//! Keep the assignments, since the right number of wrong answers can look plausible.
//! Each word lists facts, choice labels and numbers in the fixture's order.
//! For objectives we expect every optimal assignment, not every feasible one.
#![cfg(feature = "harness")]

use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::BTreeSet;
use this_inert_generator::constraints::Problem;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Optimum {
    value: i64,
    cost: i64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Case {
    name: String,
    #[serde(default)]
    facts: Vec<String>,
    #[serde(default)]
    choices: Vec<String>,
    #[serde(default)]
    numbers: Vec<String>,
    request: Value,
    expected: Vec<String>,
    best: Option<Optimum>,
}

// Require all three domains separately. A true fact, the label "1" and
// the number 1 must not be interchangeable even if their digits agree.
fn word(case: &Case, solution: &Value) -> String {
    let name = &case.name;
    let mut result = String::new();
    let mut seen = BTreeSet::new();
    let mut facts = BTreeSet::new();
    for field in ["true", "false"] {
        for fact in solution[field].as_array().unwrap() {
            let key = fact.as_str().unwrap();
            assert!(seen.insert(key), "{name} repeats {key}");
            if field == "true" {
                facts.insert(key);
            }
        }
    }
    assert_eq!(
        seen,
        case.facts.iter().map(String::as_str).collect(),
        "{name}"
    );
    for key in &case.facts {
        result.push(if facts.contains(key.as_str()) {
            '1'
        } else {
            '0'
        });
    }
    let choices = solution["choices"].as_object().unwrap();
    assert_eq!(choices.len(), case.choices.len(), "{name}");
    for key in &case.choices {
        let digit = choices[key].as_str().unwrap();
        assert!(
            digit.len() == 1 && digit.as_bytes()[0].is_ascii_digit(),
            "{name}"
        );
        result.push_str(digit);
    }
    if case.numbers.is_empty() {
        assert!(solution.get("numbers").is_none(), "{name}");
    } else {
        let numbers = solution["numbers"].as_object().unwrap();
        assert_eq!(numbers.len(), case.numbers.len(), "{name}");
        for key in &case.numbers {
            let n = numbers[key].as_u64().unwrap();
            assert!(n < 10, "{name}");
            result.push(char::from(b'0' + n as u8));
        }
    }
    result
}

fn certificate(case: &Case, proof: &Value) {
    let name = &case.name;
    assert_eq!(proof["proved"], true, "{name} {proof}");
    assert!(
        proof["by"].as_str().is_some_and(|s| !s.trim().is_empty()),
        "{name} {proof}"
    );
    assert!(proof["smallest"].is_boolean(), "{name} {proof}");
    for choice in proof["choices"].as_array().unwrap() {
        assert!(
            case.choices.iter().any(|key| choice == key),
            "{name} {proof}"
        );
    }
    // All rules in these fixtures are unnamed and have no template expansion.
    let count = case.request["constraints"].as_array().unwrap().len();
    for rule in proof["constraints"].as_array().unwrap() {
        assert!(
            (1..=count).any(|i| rule == &format!("#{i}")),
            "{name} {proof}"
        );
    }
}

fn check(case: &Case, request: &Value) {
    let name = &case.name;
    let problem = Problem::parse(request).unwrap_or_else(|e| panic!("{name} {e}"));
    let answer = problem.solve();
    let result = answer.json(&problem);
    assert_eq!(answer.solutions(), case.expected.len(), "{name} {result}");
    let mut observed = Vec::new();
    for solution in result["solutions"].as_array().unwrap() {
        observed.push(word(case, solution));
        let cost = case.best.as_ref().map(|b| b.cost);
        assert_eq!(solution.get("cost"), Some(&json!(cost)), "{name}");
        assert_eq!(
            solution.get("value").cloned(),
            case.best.as_ref().map(|b| json!(b.value)),
            "{name}"
        );
    }
    observed.sort();
    assert_eq!(observed, case.expected, "{name}");
    if case.expected.is_empty() {
        assert!(answer.impossible(), "{name} {result}");
        assert_eq!(result["status"], "impossible", "{name}");
        assert!(
            result.get("no_other").is_none() && result.get("best").is_none(),
            "{name}"
        );
        certificate(case, &result["conflicting"]);
        return;
    }
    assert!(answer.solved(), "{name} {result}");
    assert_eq!(result["status"], "solved", "{name}");
    assert!(result.get("conflicting").is_none(), "{name}");
    certificate(case, &result["no_other"]);
    assert!(result["no_other"].get("differ").is_none(), "{name}");
    if let Some(best) = &case.best {
        assert_eq!(result["best"]["value"], best.value, "{name}");
        assert_eq!(result["best"]["cost"], best.cost, "{name}");
        certificate(case, &result["best"]["proof"]);
        // Each of these four examples has strictly worse feasible assignments.
        assert_eq!(result["no_other"]["cost_at_most"], best.cost, "{name}");
    } else {
        assert!(result.get("best").is_none(), "{name}");
        assert!(result["no_other"].get("cost_at_most").is_none(), "{name}");
    }
}

#[test]
fn listed_assignments_and_certificates_match_known_combinatorial_sets() {
    let cases: Vec<Case> =
        serde_json::from_str(include_str!("fixtures/combinatorial.json")).unwrap();
    let mut names = BTreeSet::new();
    assert!(!cases.is_empty());
    for case in cases {
        assert!(names.insert(case.name.clone()));
        let mut keys = BTreeSet::new();
        assert!(
            case.facts
                .iter()
                .chain(&case.choices)
                .chain(&case.numbers)
                .all(|key| keys.insert(key)),
            "{}",
            case.name
        );
        // Leave room to request one more answer and obtain an exclusion.
        assert!(case.expected.len() < 20);
        assert!(
            case.expected.windows(2).all(|pair| pair[0] < pair[1]),
            "{}",
            case.name
        );
        let mut request = case.request.clone();
        request["solutions"] = json!(20);
        check(&case, &request);
        request["seed"] = json!(23);
        request["constraints"].as_array_mut().unwrap().reverse();
        check(&case, &request);
    }
}

#[path = "combinatorial_families/four_vertices.rs"]
mod four_vertices;
