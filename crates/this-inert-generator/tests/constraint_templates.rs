//! Expansion order, binding scope and error precedence on the public JSON boundary.
#![cfg(feature = "harness")]

use serde_json::{Value, json};
use this_inert_generator::constraints::{self, Problem};

fn refusal(request: Value) -> String {
    Problem::parse(&request).expect_err("the request must be refused")
}

#[test]
fn inner_bindings_do_not_leak_or_expand_their_values_twice() {
    let request = json!({"constraints":[{
        "for":{"r":["A","B"]},
        "all":["before_{r}",{"for":{"r":["in","{r}"]},"each":"inside_{r}"},
               {"for":{"r":[]},"each":"{missing}"},"after_{r}"]
    }]});
    let response = constraints::run(&request).structured.unwrap();
    assert_eq!(
        response["solutions"][0]["true"],
        json!([
            "before_A",
            "inside_in",
            "inside_{r}",
            "after_A",
            "before_B",
            "after_B"
        ])
    );
}

#[test]
fn duplicate_names_take_the_last_column_and_projection_takes_the_first() {
    let data = json!([["α", "night"], ["β", "day"]]);
    for source in [json!("slots"), data.clone()] {
        let request = json!({"sets":{"slots":data},"constraints":[
            {"for":{"x,x":source},"all":["{x}"]},
            {"for":{"p":"slots"},"all":["{p}"]}
        ]});
        let response = constraints::run(&request).structured.unwrap();
        assert_eq!(
            response["solutions"][0]["true"],
            json!(["night", "day", "α", "β"])
        );
    }
}

#[test]
fn case_names_are_sorted_by_key_but_proof_references_keep_row_order() {
    let request = json!({"sets":{"slots":[["α","night"],["β","day"]]},"constraints":[
        {"name":"door","for":{"z,a":"slots"},"all":["{z}_{a}"]},{"all":["!β_day"]}
    ]});
    let response = constraints::run(&request).structured.unwrap();
    assert_eq!(response["status"], "impossible");
    let conflict = &response["conflicting"];
    assert_eq!(
        conflict["constraints"],
        json!(["\"door [a=day z=β]\"", "#2"])
    );
    assert_eq!(
        conflict["constraint_refs"],
        json!([{"input":1,"expanded":2},{"input":2,"expanded":3}])
    );
}

#[test]
fn domain_then_filter_then_expansion_then_rule_validation() {
    let domain = json!({"constraints":[{"for":{"d":["x",null]},"all":["{missing}"]}]});
    assert_eq!(
        refusal(domain),
        r#"constraint 1: "d" ranges over a list of names"#
    );
    let filter =
        json!({"constraints":[{"for":{"d":[1,"night"]},"where":"{d}>0","all":["{missing}"]}]});
    assert_eq!(
        refusal(filter),
        r#"constraint 1: "where": "{d}>0" compares "night" and "0", which are not both whole numbers"#
    );
    let rule = json!({"constraints":[{"for":{"d":["x","y"]},"all":[null,
        {"for":{"a":[1]},"where":"{d}=y","each":"{missing}"}]}]});
    assert_eq!(
        refusal(rule),
        r#"constraint 1: "{missing}" uses {missing}, which no "for" gives (given here: a, d)"#
    );
}

#[test]
fn ranges_and_flattened_lists_keep_their_distinct_limits() {
    let nested =
        |vars: Value, each: Value| json!({"constraints":[{"all":[{"for":vars,"each":each}]}]});
    let range = nested(json!({"p":"1..256","q":"1..257"}), json!("{missing}"));
    assert_eq!(
        refusal(range),
        r#"constraint 1: "for" has more than 65536 cases"#
    );
    let list = |domain| nested(json!({"q":domain}), json!(["x", "y"]));
    Problem::parse(&list("1..32768")).unwrap();
    assert_eq!(
        refusal(list("1..32769")),
        "constraint 1: a list of more than 65536"
    );
}
