//! Compatibility of plain JSON, templates and diagnostics on the public input boundary.
#![cfg(feature = "harness")]

use serde_json::{Value, json};
use this_inert_generator::constraints::{self, Problem};

fn refusal(request: Value) -> String {
    Problem::parse(&request).expect_err("request must be refused")
}

#[test]
fn nested_for_without_placeholders_still_repeats_each_entry() {
    // The two occurrences must count twice, even without a substitution.
    let expanded = json!({"constraints":[
        {"all":["gate"]},
        {"exactly":1, "of":[{"for":{"i":[1,2]}, "each":"gate"}]}
    ]});
    let direct = json!({"constraints":[{"all":["gate"]},{"exactly":1,"of":["gate","gate"]}]});
    let a = constraints::run(&expanded);
    let b = constraints::run(&direct);
    assert_eq!(a.structured.as_ref().unwrap()["status"], "impossible");
    assert_eq!(a.text, b.text);
    assert_eq!(a.structured, b.structured);
}

#[test]
fn template_errors_precede_shape_errors_even_inside_an_invalid_field() {
    let bad = json!({"constraints":[{"all":["valid"]},{"bad":[{"tag":["{oops}"]}]}]});
    assert_eq!(
        refusal(bad),
        r#"constraint 2: "{oops}" uses {oops}, which no "for" gives (given here: none)"#
    );
    let unmatched = json!({"constraints":[{"name":"gate","any":["ok","bad{"]}]});
    assert_eq!(
        refusal(unmatched),
        r#"constraint 1: "bad{" has a "{" without its "}""#
    );
}

#[test]
fn a_repeated_name_keeps_its_trimmed_identity_and_domain() {
    let request = json!({
        "choices":{" saison ":[" été ",3]},
        "constraints":[{"all":[" clé ","clé","saison=3"]},{"if":["clé"],"then":["saison=3"]}]
    });
    let outcome = constraints::run(&request);
    let solution = &outcome.structured.as_ref().unwrap()["solutions"][0];
    assert_eq!(solution["true"], json!(["clé"]));
    assert_eq!(solution["choices"], json!({"saison":"3"}));
    assert_eq!(
        refusal(json!({"choices":{"élément":[" été ",3," 3 "]}})),
        r#"choice "élément": the value "3" is listed twice"#
    );
}

#[test]
fn oversized_ties_report_the_first_expanded_constraint() {
    let names = vec!["x"; 1500];
    let request = json!({"constraints":[
        {"for":{"i":[1,2]}, "name":"gate", "if":names, "then":names}
    ]});
    assert_eq!(
        refusal(request),
        r#"the request is too large once written out; constraint 1 ("gate [i=1]") weighs most: list fewer literals in it, or split it"#
    );
}
