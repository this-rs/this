//! Replay Studio's archipelagos using only its public input and output.
//! Run the full series in release with --test constraint_archipelagos -- --ignored --nocapture.
#![cfg(feature = "harness")]

use serde_json::{Value, json};
use std::collections::HashMap;
use std::time::Instant;
use this_inert_generator::constraints;

fn archipelago(n: usize, seed: usize) -> Value {
    // Each group of four islands has 128 rooms. Keep room and route order
    // stable, since the seed also controls the order of placements.
    const WIDTHS: [usize; 4] = [26, 34, 30, 38];
    let islands = n / 32;
    let mut links = Vec::with_capacity(2 * n);
    let mut forts = Vec::with_capacity(n - 3 * islands);
    let mut rules = vec![
        json!({"name":"distances","for":{"p,q":"archipel"},"at_most":1,
               "of":["relique_{p}","relique_{q}"]}),
        json!({"name":"garnison","for":{"p,a,b,t":"fort"},
               "all":["garde_{p}>={a}","garde_{p}<={b}"]}),
        json!({"name":"protection","for":{"p,a,b,t":"fort"},
               "if":["relique_{p}"],"then_any":["garde_{p}>={t}","balise_{p}"]}),
    ];
    for i in 0..islands {
        let w = WIDTHS[i % 4];
        // Coastal ring, inland shortcuts, then ferries at four distances.
        for j in 0..w {
            links.push(json!([
                format!("I{i}s{j}"),
                format!("I{i}s{}", (j + 1) % w)
            ]));
            if j.is_multiple_of(2) {
                links.push(json!([
                    format!("I{i}s{j}"),
                    format!("I{i}s{}", (j + 5) % w)
                ]));
            }
        }
        let mut k = 0;
        for (distance, count) in [(1, 8), (3, 4), (7, 3), (31, 1)] {
            let other = (i + distance) % islands;
            for _ in 0..count {
                let a = (3 * i + seed + 7 * k) % w;
                let b = (2 * (seed + 5 * i + k) + 1) % WIDTHS[other % 4];
                links.push(json!([format!("I{i}s{a}"), format!("I{other}s{b}")]));
                k += 1;
            }
        }

        // The landing and its two annexes have explicit rules. All other
        // rooms use a table of staffing bounds and protection thresholds.
        let mut landing = vec![format!("!relique_I{i}s0"), format!("!balise_I{i}s0")];
        for j in 0..w {
            let p = format!("I{i}s{j}");
            let lo = (i + j + seed) % 3;
            let hi = 2 + (i + 2 * j + seed) % 3;
            let threshold = 2 + (2 * i + j + seed) % 3;
            if j < 3 {
                landing.extend([format!("garde_{p}>={lo}"), format!("garde_{p}<={hi}")]);
                rules.push(
                    json!({"name":format!("veille {p}"),"if":[format!("relique_{p}")],
                    "then_any":[format!("garde_{p}>={threshold}"),format!("balise_{p}")]}),
                );
            } else {
                forts.push(json!([p, lo, hi, threshold]));
            }
        }
        rules.push(json!({"name":format!("accueil {i}"),"all":landing}));

        // Guards share a quota across the strait. Relics stay local.
        let next = (i + 1) % islands;
        let patrol: Vec<_> = (0..w)
            .step_by(2)
            .map(|j| format!("garde_I{i}s{j}"))
            .chain(
                (1..WIDTHS[next % 4])
                    .step_by(2)
                    .map(|j| format!("garde_I{next}s{j}")),
            )
            .collect();
        let quota = 3 * patrol.len() / 2 + (i + seed) % 4;
        rules.push(json!({"name":format!("patrouille {i}"),"exactly":quota,"of":patrol}));
        let relics: Vec<_> = (0..w).map(|j| format!("relique_I{i}s{j}")).collect();
        rules.push(json!({"name":format!("sanctuaire {i}"),"exactly":w/6,"of":relics}));
    }
    assert_eq!(links.len(), 2 * n);
    assert_eq!(links.len() + 2 * forts.len() + rules.len() - 3, 4 * n);
    // Move the three large arrays into the request, avoiding a second copy.
    let mut request = json!({
        "sets":{"fort":[]}, "maps":{"archipel":{"links":[]}},
        "numbers":[{"for":{"p":"archipel"},"name":"garde_{p}","min":0,"max":4}],
        "constraints":[], "seed":seed
    });
    request["sets"]["fort"] = Value::Array(forts);
    request["maps"]["archipel"]["links"] = Value::Array(links);
    request["constraints"] = Value::Array(rules);
    request
}

fn verify(n: usize, seed: usize, solution: &Value) {
    assert_eq!(solution["choices"], json!({}));
    assert_eq!(solution.get("cost"), Some(&Value::Null));
    let guards = solution["numbers"].as_object().unwrap();
    assert_eq!(guards.len(), n);
    let mut facts = HashMap::with_capacity(2 * n);
    for (field, active) in [("true", true), ("false", false)] {
        for value in solution[field].as_array().unwrap() {
            let key = value.as_str().unwrap();
            assert!(facts.insert(key, active).is_none(), "duplicate fact {key}");
        }
    }
    assert_eq!(facts.len(), 2 * n);

    // Reconstruct from the coordinates alone. Each odd room charges the
    // preceding patrol, including the wrap from island zero to the last.
    let islands = n / 32;
    let mut patrols = vec![0; islands];
    let mut relics = vec![[false; 38]; islands];
    for (i, sites) in relics.iter_mut().enumerate() {
        let (half, quota) = [(13, 4), (17, 5), (15, 5), (19, 6)][i % 4];
        let mut count = 0;
        for (j, site) in sites.iter_mut().enumerate().take(2 * half) {
            let room = format!("I{i}s{j}");
            *site = facts[format!("relique_{room}").as_str()];
            let beacon = facts[format!("balise_{room}").as_str()];
            let g = guards[&format!("garde_{room}")].as_u64().unwrap();
            let lo = (seed + i + j) % 3;
            let hi = 2 + (seed + i + 3 - j % 3) % 3;
            assert!((lo as u64..=hi as u64).contains(&g), "staff at {room}");
            patrols[(i + islands - j % 2) % islands] += g;
            if j == 0 {
                assert!(!*site && !beacon, "landing {room}");
            }
            if *site {
                let minimum = 2 + (seed + j + 3 - i % 3) % 3;
                assert!(beacon || g >= minimum as u64, "protection at {room}");
                count += 1;
            }
        }
        assert_eq!(count, quota, "relics on island {i}");
    }
    drop(facts);

    // Check every incoming edge, including ferries crossing the end of
    // the archipelago. No adjacency list or generated link is consulted.
    let mut checked = 0;
    for (i, sites) in relics.iter().enumerate() {
        let target = [45, 48, 51, 48][i % 4] + (seed + i) % 4;
        assert_eq!(patrols[i], target as u64, "patrol {i}");
        let w = [26, 34, 30, 38][i % 4];
        for j in 0..w {
            assert!(!(sites[j] && sites[(j + w - 1) % w]), "ring at I{i}s{j}");
            checked += 1;
            if j % 2 == 1 {
                assert!(
                    !(sites[j] && sites[(j + w - 5) % w]),
                    "shortcut at I{i}s{j}"
                );
                checked += 1;
            }
        }
        for k in 0..16 {
            let distance = match k {
                0..=7 => 1,
                8..=11 => 3,
                12..=14 => 7,
                _ => 31,
            };
            let origin = (i + islands - distance) % islands;
            let to = (1 + 2 * seed + 10 * origin + 2 * k) % w;
            let from = (seed + 3 * origin + 7 * k) % [26, 34, 30, 38][origin % 4];
            assert!(
                !(sites[to] && relics[origin][from]),
                "ferry I{origin}s{from} to I{i}s{to}"
            );
            checked += 1;
        }
    }
    assert_eq!(checked, 2 * n);
}

fn check(n: usize, seed: usize) {
    let request = archipelago(n, seed);
    let start = Instant::now();
    let outcome = constraints::run(&request);
    let elapsed = start.elapsed();
    drop(request);
    eprintln!(
        "archipelago rooms={n} seed={seed} links={} rules={} elapsed={elapsed:?}",
        2 * n,
        4 * n
    );
    assert!(
        !outcome.invalid_arguments && outcome.refused.is_none(),
        "{}",
        outcome.text
    );
    let reply = outcome.structured.unwrap();
    assert_eq!(reply["status"], "solved", "rooms={n} seed={seed}");
    assert_eq!(
        outcome.text,
        "SOLUTION, checked against every constraint:\nListing limit reached.\nTotal unknown.\n\
         … 1 more in the structured result"
    );
    assert!(reply["conflicts"].is_u64());
    assert_eq!(
        reply["counts"],
        json!({"listed":1,"total":null,"optimal":null})
    );
    let solutions = reply["solutions"].as_array().unwrap();
    assert_eq!(solutions.len(), 1);
    verify(n, seed, &solutions[0]);
}

#[test]
fn guarded_archipelago() {
    check(4096, 17);
}

#[test]
#[ignore = "full Studio archipelago series, time the public call in release"]
fn studio_archipelago_series() {
    for n in [4096, 16_384, 32_768, 65_536, 131_072, 262_144] {
        for seed in [17, 41, 83] {
            check(n, seed);
        }
    }
}
