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

#[test]
fn streamed_map_rows_keep_orientation_shadowing_and_case_labels() {
    let map = json!({"port":{"links":[[" est ", 1],[1,"ouest"],["nord","est"]]}});
    let result = constraints::run(&json!({"maps":map,"constraints":[
        {"for":{"p,p":"port"},"all":["end_{p}"]},
        {"for":{"p,q":"port"},"all":["road_{p}_{q}"]}
    ]}))
    .structured
    .unwrap();
    assert_eq!(
        result["solutions"][0]["true"],
        json!([
            "end_1",
            "end_ouest",
            "end_est",
            "road_est_1",
            "road_1_ouest",
            "road_nord_est"
        ])
    );

    let conflict = constraints::run(&json!({
        "maps":{"m":{"links":[["b","é]"],["c","d"]]}},
        "constraints":[
            {"name":"entrée [nord]","for":{"z,a":"m"},"all":["{z}_{a}"]},
            {"all":["!b_é]"]}
        ]
    }));
    assert!(conflict.text.contains("entrée [nord]"));
    assert!(conflict.text.contains("a=é] z=b"));
    let data = conflict.structured.unwrap();
    assert_eq!(
        data["conflicting"]["constraint_refs"],
        json!([
            {"input":1,"expanded":1},{"input":2,"expanded":3}
        ])
    );
}

#[test]
fn reusable_templates_keep_source_values_and_variable_length_lists_separate() {
    let request = json!({
        "sets":{"room":[["{r}",1,"west"],["s",2,"east"]]},
        "numbers":[{"for":{"r,n":"room"},"name":"g_{r}","min":"{n}","max":"{n}"}],
        "choices":[{"for":{"r":"room"},"name":"w_{r}","values":["door_{r}"]}],
        "constraints":[{"for":{"r,n":"room"},"all":["site_{r}",
            {"for":{"x":[1,2]},"where":"{x}<={n}","each":"unit_{r}_{x}"}]}]
    });
    let y = constraints::run(&request).structured.unwrap();
    let s = &y["solutions"][0];
    assert_eq!(s["numbers"], json!({"g_{r}":1,"g_s":2}));
    assert_eq!(s["choices"], json!({"w_{r}":"door_{r}","w_s":"door_s"}));
    assert_eq!(
        s["true"],
        json!(["site_{r}", "unit_{r}_1", "site_s", "unit_s_1", "unit_s_2"])
    );
}

#[test]
fn streamed_domains_respect_whitespace_in_map_expressions() {
    // Older requests can contain map and table names with non-ASCII spaces.
    // These must not take precedence over a multi-word domain expression.
    for sep in ["\t", "\u{a0}", "\u{2003}"] {
        let near = format!("bay{sep}near{sep}a");
        let both = format!("bay{sep}both{sep}ways");
        let mut r = json!({
            "maps":{"bay":{"links":[["a","b"],["a","c"]]},
                    (near.clone()):{"places":["m","n"]},
                    (both.clone()):{"links":[["m","n"]]}},
            "constraints":[
                {"for":{"p":near},"all":["active_{p}"]},
                {"for":{"p,q":both},"all":["edge_{p}_{q}"]}
            ]
        });
        let expected = json!([
            "active_b", "active_c", "edge_b_a", "edge_c_a", "edge_a_b", "edge_a_c"
        ]);
        let result = |input: &Value| {
            constraints::run(input).structured.unwrap()["solutions"][0]["true"].clone()
        };
        assert_eq!(result(&r), expected);
        r["maps"].as_object_mut().unwrap().remove(&near);
        r["sets"] = json!({ (near.clone()):["x","y"] });
        assert_eq!(result(&r), expected);
        for rule in r["constraints"].as_array_mut().unwrap() {
            rule["where"] = json!("{p}={p}");
        }
        assert_eq!(result(&r), expected);
    }
}
