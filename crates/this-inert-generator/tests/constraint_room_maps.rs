//! Replay Studio's guarded rooms using only the public request and response.
//! For the full series run in release with --test constraint_room_maps -- --ignored --nocapture.
#![cfg(feature = "harness")]

use serde_json::{Value, json};
use std::collections::BTreeSet;
use std::time::Instant;
use this_inert_generator::constraints;

const WING: usize = 16;

fn dungeon(n: usize, seed: u64) -> Value {
    let rooms: Vec<_> = (0..n)
        .map(|i| json!([i.to_string(), (i % WING) / 6]))
        .collect();
    let mut links = vec![];
    for i in 0..n {
        if i % WING != WING - 1 {
            links.push([i.to_string(), (i + 1).to_string()]);
        }
    }
    for i in 0..n - WING {
        if i % WING == 0 || i % WING == WING - 1 {
            links.push([i.to_string(), (i + WING).to_string()]);
        }
    }
    let mut rules = vec![
        json!({"name":"arrivée","all":["gardes_0=0","!coffre_0","!piege_0"]}),
        json!({"name":"garnison","for":{"s,minimum":"salle"},"at_least":"{minimum}","of":["gardes_{s}"]}),
        json!({"name":"éloignement","for":{"a,b":"donjon"},"at_most":1,"of":["coffre_{a}","coffre_{b}"]}),
        json!({"name":"protection","for":{"s":"salle"},"if":["coffre_{s}"],"then_any":["gardes_{s}>=2","piege_{s}"]}),
    ];
    for wing in 0..n / WING {
        for (prefix, total) in [("gardes", 24), ("coffre", 2)] {
            let terms: Vec<_> = (wing * WING..(wing + 1) * WING)
                .map(|i| format!("{prefix}_{i}"))
                .collect();
            rules.push(json!({"name":format!("{prefix} aile {wing}"),"exactly":total,"of":terms}));
        }
    }
    json!({
        "sets":{"salle":rooms}, "maps":{"donjon":{"links":links}},
        "numbers":[{"for":{"s":"salle"},"name":"gardes_{s}","min":0,"max":3}],
        "constraints":rules, "seed":seed
    })
}

fn check(n: usize, seed: u64) {
    let request = dungeon(n, seed);
    let start = Instant::now();
    let outcome = constraints::run(&request);
    let elapsed = start.elapsed();
    let reply = outcome.structured.unwrap();
    eprintln!(
        "rooms={n} seed={seed} {:?} status={}",
        elapsed, reply["status"]
    );
    assert_eq!(reply["status"], "solved", "rooms={n} seed={seed}");
    assert_eq!(
        reply["counts"],
        json!({"listed":1,"total":null,"optimal":null})
    );
    let solutions = reply["solutions"].as_array().unwrap();
    assert_eq!(solutions.len(), 1);
    let s = &solutions[0];
    let numbers = s["numbers"].as_object().unwrap();
    assert_eq!(numbers.len(), n);
    let mut facts = BTreeSet::new();
    let mut active = BTreeSet::new();
    for truth in ["true", "false"] {
        for value in s[truth].as_array().unwrap() {
            let key = value.as_str().unwrap();
            assert!(facts.insert(key));
            if truth == "true" {
                active.insert(key);
            }
        }
    }
    assert_eq!(facts.len(), 2 * n);
    let has = |kind: &str, i: usize| {
        let key = format!("{kind}_{i}");
        assert!(facts.contains(key.as_str()));
        active.contains(key.as_str())
    };
    assert_eq!(numbers["gardes_0"], 0);
    assert!(!has("piege", 0) && !has("coffre", 0));
    // Check contacts directly by coordinates, without consulting the generated links.
    for wing in (0..n).step_by(WING) {
        let (mut guards, mut chests) = (0, 0);
        for j in 0..WING {
            let i = wing + j;
            let g = numbers[&format!("gardes_{i}")].as_u64().unwrap();
            let minimum = match j {
                0..=5 => 0,
                6..=11 => 1,
                _ => 2,
            };
            assert!((minimum..=3).contains(&g));
            guards += g;
            let trapped = has("piege", i);
            if has("coffre", i) {
                chests += 1;
                assert!(g >= 2 || trapped);
                if j > 0 {
                    assert!(!has("coffre", i - 1));
                }
                if wing > 0 && (j == 0 || j == WING - 1) {
                    assert!(!has("coffre", i - WING));
                }
            }
        }
        assert_eq!((guards, chests), (24, 2), "wing {wing}");
    }
}

#[test]
fn populated_at_the_map_limit() {
    check(16_384, 17);
}

#[test]
#[ignore = "full Studio room series, time the public call in release"]
fn studio_room_series() {
    for n in [128, 512, 1024, 2048, 4096] {
        for seed in [17, 41, 83, 149, 283] {
            check(n, seed);
        }
    }
    for seed in [
        397, 479, 587, 673, 761, 877, 983, 1097, 3, 5, 7, 9, 11, 13, 15, 19,
    ] {
        check(4096, seed);
    }
    for n in [5120, 6144, 7168, 8192, 16384] {
        for seed in [17, 41, 83] {
            check(n, seed);
        }
    }
}

#[test]
fn populated_at_the_previous_linked_map_limit() {
    check(65_536, 17);
}

#[test]
#[ignore = "extended Studio room series, time the public call in release"]
fn extended_room_series() {
    for n in [32_768, 65_536] {
        for seed in [17, 41, 83, 149, 283] {
            check(n, seed);
        }
    }
}

fn sparse_map() -> Value {
    // The map has many places, but only two staffed sites. Its size must
    // still select the direct path, even when general search could finish.
    let places: Vec<_> = (0..16_385).collect();
    json!({
        "maps":{"bay":{"places":places}},
        "numbers":[{"name":"a","min":0,"max":1},{"name":"b","min":0,"max":1}],
        "constraints":[{"exactly":1,"of":["a","b"]},{"exactly":1,"of":["x","y"]}]
    })
}

#[test]
fn large_layout_misses_stay_open_without_fallback_or_proof() {
    let mut request = sparse_map();
    let result = constraints::run(&request).structured.unwrap();
    assert_eq!(result["status"], "solved");
    request["constraints"]
        .as_array_mut()
        .unwrap()
        .push(json!({"all":["!x","!y"]}));
    let out = constraints::run(&request);
    assert!(out.text.contains("General search was not run"));
    let v = out.structured.unwrap();
    assert_eq!(v["status"], "unknown");
    assert_eq!(v["conflicts"], 0);
    assert_eq!(v["solutions"], json!([]));
    assert_eq!(v["counts"], json!({"listed":0,"total":null,"optimal":null}));
    assert!(v.get("conflicting").is_none());
    request["maps"]["bay"]["places"]
        .as_array_mut()
        .unwrap()
        .pop();
    assert_eq!(
        constraints::run(&request).structured.unwrap()["status"],
        "impossible"
    );
}

#[test]
fn extended_maps_keep_format_and_search_limits_separate() {
    let mut request = sparse_map();
    for (field, value) in [
        ("solutions", json!(2)),
        ("minimize", json!(["a"])),
        ("choices", json!({"c":["z"]})),
    ] {
        request[field] = value;
        assert!(constraints::Problem::parse(&request).is_err());
        request.as_object_mut().unwrap().remove(field);
    }
    request["numbers"] = json!([{"name":"g_{p}","min":0,"max":1,"for":{"p":[]}}]);
    assert!(
        constraints::Problem::parse(&request)
            .unwrap_err()
            .contains("at least one declared number")
    );
    let too_many: Vec<_> = (0..262_145).collect();
    request["maps"]["bay"]["places"] = json!(too_many);
    assert!(
        constraints::Problem::parse(&request)
            .unwrap_err()
            .contains("262144 places")
    );
    request["maps"]["bay"] = json!({"grid":[129,128]});
    assert!(
        constraints::Problem::parse(&request)
            .unwrap_err()
            .contains("16384 places")
    );
}

#[test]
fn only_direct_link_templates_may_exceed_the_regular_range() {
    let mut request = sparse_map();
    let mut links = vec![];
    for i in 0..16_385 {
        for delta in 1..=4 {
            links.push([i, (i + delta) % 16_385]);
        }
    }
    request["maps"]["bay"] = json!({"links":links});
    let simple = json!({"for":{"p,q":"bay"},"at_most":1,"of":["site_{p}","site_{q}"]});
    request["constraints"] = json!([simple]);
    constraints::Problem::parse(&request).unwrap();
    request["constraints"][0]["where"] = json!("{p}!={q}");
    assert!(
        constraints::Problem::parse(&request)
            .unwrap_err()
            .contains("65536 cases")
    );
    request["constraints"] = json!([{"all":[{"for":{"p,q":"bay"},"each":"site_{p}"}]}]);
    assert!(
        constraints::Problem::parse(&request)
            .unwrap_err()
            .contains("65536 cases")
    );
    request["constraints"] = json!([{"all":[{"for":{"p":"1..65536"},"each":"site_{p}"},"extra"]}]);
    assert!(
        constraints::Problem::parse(&request)
            .unwrap_err()
            .contains("a list of more than 65536")
    );
}

#[test]
#[ignore = "largest Studio room series, time the public call in release"]
fn wide_room_series() {
    for (n, seeds) in [
        (131_072, [1013, 2039, 4051, 8123, 16267]),
        (262_144, [32771, 65537, 131101, 262147, 524309]),
    ] {
        for seed in seeds {
            check(n, seed);
        }
    }
}

#[test]
fn wide_tables_are_for_single_streamed_layouts_only() {
    let places: Vec<_> = (0..65_537).collect();
    let mut request = sparse_map();
    request["sets"] = json!({"crew": places});
    let error = |r: &Value| constraints::Problem::parse(r).unwrap_err();
    assert!(error(&request).contains("65536 members"));
    request["maps"]["bay"]["places"] = json!(places);
    // A wide map still cannot ask for several solutions or an objective.
    request["solutions"] = json!(2);
    assert!(error(&request).contains("one direct area layout"));
    request.as_object_mut().unwrap().remove("solutions");
    request["constraints"][0] = json!({"for":{"p":"crew"},"all":["!closed_{p}"]});
    let result = constraints::run(&request).structured.unwrap();
    assert_eq!(result["status"], "unknown");
    assert_eq!(result["conflicts"], 0);
    for rule in [
        json!({"for":{"p":"crew","q":["a"]},"all":[]}),
        json!({"for":{"p":"bay"},"where":"{p} != 5","all":[]}),
        json!({"for":{"p":"crew"},"all":[{"for":{"q":["a"]},"each":"!z"}]}),
        json!({"all":[{"for":{"p":"crew"},"each":"!z"}]}),
    ] {
        request["constraints"][0] = rule;
        assert!(error(&request).contains("65536 cases"));
    }
    request["constraints"][0] = json!({"for":{"a,b":"pairs of bay"},"all":[]});
    assert!(error(&request).contains("65536 pairs"));
    request["numbers"] = json!([{"for":{"p":"crew"},"name":"g_{p}","min":0,"max":5}]);
    assert!(error(&request).contains("300000 values"));
}

#[test]
fn empty_local_rows_count_toward_the_expanded_limit() {
    let mut request = sparse_map();
    let row = json!({"for":{"p":"1..65536"},"all":[]});
    request["constraints"] = json!([row,row,row,row,{"all":[]}]);
    let err = constraints::Problem::parse(&request).unwrap_err();
    assert_eq!(err, "at most 262144 constraints");
}
