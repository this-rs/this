//! Small labelled examples with independently known, complete answer sets.
//! Keep the assignments, since the right number of wrong answers can look plausible.
//! The fixture's order lists the names. Each digit in an expected word is the
//! corresponding truth value, numeric choice label or nonnegative integer.
//! For objectives we expect every optimal assignment, not every feasible one.
#![cfg(feature = "harness")]

use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use this_inert_generator::constraints::Problem;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Case {
    name: String,
    order: Vec<String>,
    request: Value,
    expected: Vec<String>,
    best: Option<i64>,
}

fn word(case: &Case, solution: &Value) -> String {
    let mut digits = BTreeMap::new();
    let mut insert = |key: &str, digit: &str| {
        assert!(
            digit.len() == 1 && digit.as_bytes()[0].is_ascii_digit(),
            "{}",
            case.name
        );
        assert!(
            digits.insert(key.to_owned(), digit.to_owned()).is_none(),
            "{} repeats {key}",
            case.name
        );
    };
    for (field, digit) in [("false", "0"), ("true", "1")] {
        for fact in solution[field].as_array().unwrap() {
            insert(fact.as_str().unwrap(), digit);
        }
    }
    for (name, value) in solution["choices"].as_object().unwrap() {
        insert(name, value.as_str().unwrap());
    }
    if let Some(numbers) = solution.get("numbers") {
        for (name, value) in numbers.as_object().unwrap() {
            insert(name, &value.as_i64().unwrap().to_string());
        }
    }
    assert_eq!(digits.len(), case.order.len(), "{}", case.name);
    case.order
        .iter()
        .map(|name| digits.remove(name).unwrap())
        .collect()
}

fn certificate(name: &str, proof: &Value) {
    assert_eq!(proof["proved"], true, "{name} {proof}");
    assert!(
        proof["by"].as_str().is_some_and(|s| !s.is_empty()),
        "{name} {proof}"
    );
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
        assert_eq!(solution["value"], json!(case.best), "{name}");
    }
    observed.sort();
    assert_eq!(observed, case.expected, "{name}");
    if case.expected.is_empty() {
        assert!(answer.impossible(), "{name} {result}");
        assert_eq!(result["status"], "impossible", "{name}");
        certificate(name, &result["conflicting"]);
        return;
    }
    assert!(answer.solved(), "{name} {result}");
    assert_eq!(result["status"], "solved", "{name}");
    certificate(name, &result["no_other"]);
    assert!(result["no_other"].get("differ").is_none(), "{name}");
    if let Some(best) = case.best {
        assert_eq!(result["best"]["value"], best, "{name}");
        certificate(name, &result["best"]["proof"]);
        if let Some(bound) = result["no_other"].get("cost_at_most") {
            assert_eq!(bound, &result["best"]["cost"], "{name}");
        }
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
