//! Hand-counted repairs of a guarded call. Same rank need not mean same effect.
use serde_json::{Value, json};
use std::collections::BTreeSet;
use this_inert_generator::resolve::{Limits, Origin, Status, Theory};

fn resolve(host: Value, call: &Value) -> Value {
    let (mut t, _) = Theory::parse(&host).unwrap();
    t.begin_guarded_call();
    let q = t.extend(call).unwrap();
    let a = t.resolve(&q, Limits::DEFAULT);
    assert_eq!(a.status(), Status::Conflict);
    assert!(a.cheapest_proved());
    let v = a.json(&t);
    assert_eq!(v["status"], "conflict");
    assert_eq!(v["conflict"]["proved"], true);
    assert_eq!(v["cheapest_proved"], true);
    assert_eq!(v["repair_order"], json!(["host_cost", "call_cost"]));
    assert_eq!(v["no_other_repair"], a.no_other_repair());
    assert_eq!(v["repairs_open"], false);
    let rows = v["repairs"].as_array().unwrap();
    assert_eq!(rows.len(), a.repairs().len());
    for (row, repair) in rows.iter().zip(a.repairs()) {
        assert_eq!(row["cost"], repair.cost);
        let dropped = row["give_up"].as_array().unwrap();
        assert_eq!(dropped.len(), repair.give_up.len());
        for (item, &id) in dropped.iter().zip(&repair.give_up) {
            assert_eq!(item["id"], id.index());
            assert_eq!(item["text"], t.describe(id));
            assert_eq!(item["trust"], t.trust_of(id).unwrap());
            let origin = match t.origin_of(id) {
                Origin::Host => "host",
                Origin::Call => "call",
            };
            assert_eq!(item["origin"], origin);
        }
    }
    v
}

#[test]
fn dropping_an_unrelated_statement_has_the_same_price_but_leaves_the_conflict() {
    for known in [["c0", "c5"], ["c5", "c0"]] {
        let v = resolve(
            json!({"rules":[{"if":["c5"],"then":["!c5"]}]}),
            &json!({"known":known,"repairs":2}),
        );
        assert_eq!(v["no_other_repair"], true);
        let [row] = v["repairs"].as_array().unwrap().as_slice() else {
            panic!("{v}")
        };
        let [item] = row["give_up"].as_array().unwrap().as_slice() else {
            panic!("{v}")
        };
        assert_eq!(item["literal"], "c5");
        assert_eq!(item["kind"], "stated");
        assert_eq!(item["origin"], "call");
        assert_eq!(row["cost"], 1000);
    }
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
enum DropItem {
    HostA,
    HostRule,
    Blue,
    NotA,
    CallRule,
}

fn check(host_wants_a: bool, weight: u64, rule_trust: Option<u64>, mode: Option<&str>, cap: usize) {
    use DropItem::*;
    let host = json!({"assumed":[{"claim":"a","trust":2}],
        "rules":[{"name":"gate","any":[if host_wants_a {"a"} else {"!a"}],"trust":weight}]});
    let mut call = json!({"choices":[{"name":"mode","values":["red","blue"]}],
        "known":["spare","mode=blue"],"assumed":[{"claim":"!a","trust":2}],
        "rules":[{"name":"gate","if":["a"],"then":["mode=red"]}],
        "what_if":mode.as_slice(),"repairs":cap,"consequences":false});
    if let Some(trust) = rule_trust {
        call["rules"][0]["trust"] = json!(trust);
    }
    let v = resolve(host.clone(), &call);
    let context = || format!("host {host}, call {call}, answer {v}");

    // With a false, blue satisfies everything the call asks, unless red is
    // supposed. With a true, either blue or the rule requiring red must go.
    // The unrelated 'spare' is never needed. No proper superset is a repair.
    let mut expected = Vec::new();
    for a in [false, true] {
        for blue in [false, true] {
            if mode.is_some_and(|m| blue != (m == "mode=blue")) || (mode.is_none() && !a && !blue) {
                continue;
            }
            let mut lost = BTreeSet::new();
            let (mut h, mut c) = (0, 0);
            if a != host_wants_a {
                lost.insert(HostRule);
                h += weight;
            }
            if a {
                lost.insert(NotA);
                c += 2;
            } else {
                lost.insert(HostA);
                h += 2;
            }
            if !blue {
                lost.insert(Blue);
                c += 1000;
            }
            if a && blue {
                lost.insert(CallRule);
                c += rule_trust.unwrap_or(1000);
            }
            expected.push(((h, c), lost));
        }
    }
    expected.sort();
    let rows = v["repairs"].as_array().unwrap();
    assert_eq!(rows.len(), cap.min(expected.len()), "{}", context());
    assert_eq!(v["no_other_repair"], cap > expected.len(), "{}", context());
    let mut seen = BTreeSet::new();
    for (row, &((h, c), _)) in rows.iter().zip(&expected) {
        assert_eq!(row["host_cost"], h, "{}", context());
        assert_eq!(row["call_cost"], c, "{}", context());
        assert_eq!(row["cost"], h + c, "{}", context());
        let mut lost = BTreeSet::new();
        for d in row["give_up"].as_array().unwrap() {
            let item = match (
                d["origin"].as_str(),
                d["kind"].as_str(),
                d["literal"].as_str(),
            ) {
                (Some("host"), Some("assumed"), Some("a")) => HostA,
                (Some("host"), Some("rule"), None) => HostRule,
                (Some("call"), Some("stated"), Some("mode=blue")) => Blue,
                (Some("call"), Some("assumed"), Some("!a")) => NotA,
                (Some("call"), Some("rule"), None) => CallRule,
                _ => panic!("unexpected withdrawal {d} {}", context()),
            };
            let trust = match item {
                HostA | NotA => 2,
                HostRule => weight,
                Blue => 1000,
                CallRule => rule_trust.unwrap_or(1000),
            };
            assert_eq!(d["trust"], trust);
            if matches!(item, HostRule | CallRule) {
                assert_eq!(d["name"], "gate");
                assert_eq!(d["rule"], 1);
            }
            assert!(lost.insert(item), "{}", context());
        }
        // Tied ranks allow either order, but never a duplicate or an invalid set.
        assert!(expected.contains(&((h, c), lost.clone())), "{}", context());
        assert!(seen.insert(lost), "{}", context());
    }
}

#[test]
fn guarded_choices_and_rules_report_the_exact_ranked_repairs() {
    for host_wants_a in [false, true] {
        for weight in [1, 2, 3] {
            for trust in [None, Some(1), Some(2)] {
                for mode in [None, Some("mode=red"), Some("mode=blue")] {
                    for cap in [1, 2, 3, 4] {
                        check(host_wants_a, weight, trust, mode, cap);
                    }
                }
            }
        }
    }
}
