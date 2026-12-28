//! Map expansion at the public JSON boundary.
#![cfg(feature = "harness")]

use serde_json::{Value, json};
use this_inert_generator::constraints::{self, Problem};

fn solution(request: Value) -> Value {
    let result = constraints::run(&request).structured.unwrap();
    assert_eq!(result["status"], "solved");
    result["solutions"][0].clone()
}

#[test]
fn neighborhoods_follow_place_order_and_belong_to_one_map() {
    let out = solution(json!({
        "maps":{
            "c":{"places":["c","b","a","isolé"],"links":[["c","a"],["b","c"]]},
            "g":{"grid":[2,2],"diagonal":true}
        },
        "constraints":[
            {"for":{"q":"c near c"},"all":["g_{q}"]},
            {"for":{"p":"g near 0,0"},"all":["pos_{p}"]},
            {"for":{"q":"c near isolé"},"all":["never"]},
            {"for":{"p":"c near b"},"all":["d_{p}"]}
        ]
    }));
    assert_eq!(
        out["true"],
        json!(["g_b", "g_a", "pos_1,0", "pos_0,1", "pos_1,1", "d_c"])
    );
}

#[test]
fn drawing_skips_only_the_missing_choice_value_and_reuses_no_text() {
    let out = solution(json!({
        "maps":{"c":{"grid":[2,1]}},
        "choices":{"clé":["0,0"]},
        "constraints":[{"all":["sol_0,0_0,0","sol_1,0_1,0","clé=0,0"]}],
        "draw":{"map":"c","as":[["🔑","clé={p}"],["·","sol_{p}_{ p }"]]}
    }));
    assert_eq!(out["drawing"], "🔑·");
}

#[test]
fn link_endpoints_keep_their_order_and_are_not_expanded_recursively() {
    let out = solution(json!({
        "maps":{"g":{"links":[["a","{b}"]]}},
        "constraints":[
            {"connected":"g","places":"p_{p}","links":"e_{ b }_{a}_{b}","from":"a"},
            {"all":[{"for":{"x":"g"},"each":"p_{x}"},{"for":{"x,y":"g"},"each":"e_{y}_{x}_{y}"}]}
        ]
    }));
    assert_eq!(out["true"], json!(["p_a", "p_{b}", "e_{b}_a_{b}"]));
    assert_eq!(out["false"], json!([]));
}

#[test]
fn placeholders_are_checked_only_when_used_and_in_input_order() {
    let mut request = json!({
        "maps":{"c":{"grid":[1,1]}},
        "constraints":[{"connected":"c","places":"sol_{p}","links":"porte_{b}_{a}_{x}"}]
    });
    Problem::parse(&request).unwrap();
    request["maps"]["c"]["grid"] = json!([2, 1]);
    assert_eq!(
        Problem::parse(&request).unwrap_err(),
        r#"constraint 1: "porte_{b}_{a}_{x}" uses {x}, which no "for" gives (given here: a, b)"#
    );
    request["constraints"][0]["places"] = json!("sol_{x}");
    request["constraints"][0]["links"] = json!(2);
    assert_eq!(
        Problem::parse(&request).unwrap_err(),
        r#"constraint 1: "sol_{x}" uses {x}, which no "for" gives (given here: p)"#
    );
}

#[test]
fn drawing_reports_the_first_literal_error_before_the_next_placeholder() {
    let mut request = json!({
        "maps":{"c":{"grid":[2,1]}},
        "constraints":[{"all":["sol_0,0"]}],
        "draw":{"map":"c","as":[["K","clé={p}"],["·","mur_{p"]]}
    });
    assert_eq!(
        Problem::parse(&request).unwrap_err(),
        r#""draw": "clé" in "clé=0,0" is not a declared choice (no choice is declared: declare it in "choices")"#
    );
    request["draw"]["as"][0][1] = json!("sol_{p}");
    assert_eq!(
        Problem::parse(&request).unwrap_err(),
        r#""draw": "mur_{p" has a "{" without its "}""#
    );
}
