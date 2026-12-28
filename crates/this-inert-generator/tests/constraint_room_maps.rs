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
