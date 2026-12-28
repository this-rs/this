use super::*;
use std::time::Instant;

struct Rng(u64);
impl Rng {
    fn below(&mut self, n: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 % n
    }
    fn flip(&mut self) -> bool {
        self.below(2) == 0
    }
}

fn answer(request: Value) -> (Problem, Answer) {
    let p = Problem::parse(&request).unwrap_or_else(|e| panic!("{e}: {request}"));
    let a = p.solve();
    (p, a)
}

// ---- the meaning of a request, read again from its JSON by code that shares nothing with
// the module ----

type Facts = BTreeMap<String, bool>;
type Picks = BTreeMap<String, String>;

fn strings(v: &Value) -> Vec<String> {
    v.as_array()
        .map(|a| a.iter().map(|x| x.as_str().unwrap().to_string()).collect())
        .unwrap_or_default()
}

fn true_of(lit: &str, facts: &Facts, picks: &Picks) -> bool {
    let (negated, body) = match lit.strip_prefix('!') {
        Some(rest) => (true, rest),
        None => (false, lit),
    };
    let value = match body.split_once('=') {
        Some((choice, value)) => picks[choice] == value,
        None => facts[body],
    };
    value != negated
}

fn meets(c: &Value, facts: &Facts, picks: &Picks) -> bool {
    let count = |key: &str| {
        strings(&c[key])
            .iter()
            .filter(|l| true_of(l, facts, picks))
            .count()
    };
    let len = |key: &str| strings(&c[key]).len();
    if c.get("any").is_some() {
        count("any") > 0
    } else if c.get("all").is_some() {
        count("all") == len("all")
    } else if c.get("if").is_some() {
        let then = if c.get("then").is_some() {
            count("then") == len("then")
        } else {
            count("then_any") > 0
        };
        count("if") < len("if") || then
    } else if let Some(k) = c.get("at_most") {
        count("of") as u64 <= k.as_u64().unwrap()
    } else if let Some(k) = c.get("at_least") {
        count("of") as u64 >= k.as_u64().unwrap()
    } else if let Some(k) = c.get("exactly") {
        count("of") as u64 == k.as_u64().unwrap()
    } else if c.get("all_different").is_some() {
        let values: Vec<&String> = strings(&c["all_different"])
            .iter()
            .map(|ch| &picks[ch])
            .collect::<Vec<_>>()
            .into_iter()
            .collect();
        let distinct: BTreeSet<&String> = values.iter().copied().collect();
        distinct.len() == values.len()
    } else if c.get("odd").is_some() {
        count("odd") % 2 == 1
    } else {
        count("even") % 2 == 0
    }
}

/// Every assignment of the request's facts and choices, and the ones meeting all constraints.
fn every_solution(request: &Value) -> (Vec<(Facts, Picks)>, Vec<String>) {
    let choices: Vec<(String, Vec<String>)> = request["choices"]
        .as_array()
        .map(|a| {
            a.iter()
                .map(|c| (c["name"].as_str().unwrap().into(), strings(&c["values"])))
                .collect()
        })
        .unwrap_or_default();
    let mut facts = BTreeSet::new();
    let mut note = |lits: Vec<String>| {
        for l in lits {
            let body = l.trim_start_matches('!');
            if !body.contains('=') {
                facts.insert(body.to_string());
            }
        }
    };
    for c in request["constraints"].as_array().into_iter().flatten() {
        for key in ["any", "all", "if", "then", "then_any", "of", "odd", "even"] {
            note(strings(&c[key]));
        }
    }
    note(strings(&request["minimize"]));
    note(strings(&request["maximize"]));
    let facts: Vec<String> = facts.into_iter().collect();
    let mut found = vec![];
    let ways: usize = choices.iter().map(|(_, v)| v.len()).product();
    for bits in 0..1u64 << facts.len() {
        for mut way in 0..ways {
            let f: Facts = facts
                .iter()
                .enumerate()
                .map(|(i, n)| (n.clone(), bits >> i & 1 == 1))
                .collect();
            let mut p = Picks::new();
            for (name, values) in &choices {
                p.insert(name.clone(), values[way % values.len()].clone());
                way /= values.len();
            }
            let all = request["constraints"]
                .as_array()
                .into_iter()
                .flatten()
                .all(|c| meets(c, &f, &p));
            if all {
                found.push((f, p));
            }
        }
    }
    (found, facts)
}

fn reported(json: &Value) -> Vec<(Facts, Picks)> {
    json["solutions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| {
            let mut f = Facts::new();
            for n in strings(&s["true"]) {
                f.insert(n, true);
            }
            for n in strings(&s["false"]) {
                f.insert(n, false);
            }
            let p: Picks = s["choices"]
                .as_object()
                .unwrap()
                .iter()
                .map(|(k, v)| (k.clone(), v.as_str().unwrap().to_string()))
                .collect();
            (f, p)
        })
        .collect()
}

fn random_literal(rng: &mut Rng, facts: usize, choices: &[(String, Vec<String>)]) -> String {
    let negated = if rng.below(3) == 0 { "!" } else { "" };
    if !choices.is_empty() && (facts == 0 || rng.flip()) {
        let (name, values) = &choices[rng.below(choices.len() as u64) as usize];
        let value = &values[rng.below(values.len() as u64) as usize];
        format!("{negated}{name}={value}")
    } else {
        format!("{negated}f{}", rng.below(facts.max(1) as u64))
    }
}

fn random_request(rng: &mut Rng) -> Value {
    let facts = rng.below(5) as usize;
    let pool = ["a", "b", "c"];
    let choices: Vec<(String, Vec<String>)> = (0..rng.below(4))
        .map(|i| {
            let n = 1 + rng.below(3) as usize;
            let start = rng.below(3) as usize;
            let values = (0..n).map(|k| pool[(start + k) % 3].to_string()).collect();
            (format!("c{i}"), values)
        })
        .collect();
    let lits = |rng: &mut Rng, n: u64| -> Vec<String> {
        (0..rng.below(n + 1))
            .map(|_| random_literal(rng, facts, &choices))
            .collect()
    };
    let mut constraints = vec![];
    for i in 0..1 + rng.below(6) {
        let c = match rng.below(10) {
            0 => json!({"any": lits(rng, 3)}),
            1 => json!({"all": lits(rng, 2)}),
            2 => json!({"if": lits(rng, 2), "then": lits(rng, 2)}),
            3 => json!({"if": lits(rng, 2), "then_any": lits(rng, 2)}),
            4 => json!({"at_most": rng.below(4), "of": lits(rng, 4)}),
            5 => json!({"at_least": rng.below(3), "of": lits(rng, 4)}),
            6 => json!({"exactly": rng.below(3), "of": lits(rng, 4)}),
            7 if choices.len() >= 2 => {
                let picked: Vec<String> = choices
                    .iter()
                    .filter(|_| rng.flip())
                    .map(|(n, _)| n.clone())
                    .collect();
                json!({"all_different": picked})
            }
            8 => json!({"odd": lits(rng, 4)}),
            _ => json!({"even": lits(rng, 4)}),
        };
        let mut c = c;
        if rng.flip() {
            c["name"] = json!(format!("rule {i}"));
        }
        constraints.push(c);
    }
    let choices: Vec<Value> = choices
        .iter()
        .map(|(n, v)| json!({"name": n, "values": v}))
        .collect();
    json!({"choices": choices, "constraints": constraints})
}

#[test]
fn every_answer_agrees_with_every_assignment() {
    let mut rng = Rng(0x5EED_0FC0_57A1_1700);
    let (mut impossible, mut unique, mut many, mut optimal) = (0, 0, 0, 0);
    let mut by = BTreeMap::new();
    for case in 0..1_500 {
        let mut request = random_request(&mut rng);
        let (all, facts) = every_solution(&request);
        let (p, a) = answer(request.clone());
        let json = a.json(&p);
        if all.is_empty() {
            assert!(a.impossible(), "case {case}: {request}\n{}", a.text(&p));
            *by.entry(json["conflicting"]["by"].as_str().unwrap().to_string())
                .or_insert(0) += 1;
            impossible += 1;
            continue;
        }
        assert!(a.solved(), "case {case}: {request}\n{}", a.text(&p));
        for s in reported(&json) {
            assert!(
                all.contains(&s),
                "case {case}: {s:?} is not a solution of {request}"
            );
        }
        // Every solution, and the proof that there is no other.
        request["solutions"] = json!(20);
        let (p, a) = answer(request.clone());
        let json = a.json(&p);
        let got = reported(&json);
        assert_eq!(got.len(), all.len().min(20), "case {case}: {request}");
        assert!(got.iter().all(|s| all.contains(s)));
        let distinct: BTreeSet<String> = got.iter().map(|s| format!("{s:?}")).collect();
        assert_eq!(distinct.len(), got.len(), "case {case}: a solution twice");
        if all.len() < 20 {
            assert_eq!(
                json["no_other"]["proved"],
                json!(true),
                "case {case}: {request}"
            );
            if all.len() == 1 {
                unique += 1;
            }
        } else {
            many += 1;
        }
        // The best by an objective, proved best.
        if !facts.is_empty() {
            let wanted: Vec<String> = facts.iter().filter(|_| rng.flip()).cloned().collect();
            let maximize = rng.flip();
            let mut ask = request.clone();
            ask["solutions"] = json!(1);
            ask[if maximize { "maximize" } else { "minimize" }] = json!(wanted);
            let truths = |f: &Facts| wanted.iter().filter(|n| f[n.as_str()]).count();
            let least = all
                .iter()
                .map(|(f, _)| {
                    if maximize {
                        wanted.len() - truths(f)
                    } else {
                        truths(f)
                    }
                })
                .min()
                .unwrap();
            let (p, a) = answer(ask.clone());
            let json = a.json(&p);
            assert_eq!(json["best"]["cost"], json!(least), "case {case}: {ask}");
            assert_eq!(
                json["best"]["proof"]["proved"],
                json!(true),
                "case {case}: {ask}"
            );
            let best = &reported(&json)[0];
            assert!(all.contains(best));
            optimal += 1;
        }
    }
    println!(
        "impossible {impossible} {by:?}, unique {unique}, ≥ 20 solutions {many}, optimal {optimal}"
    );
    assert!(impossible >= 150 && unique >= 50 && optimal >= 500);
}

#[test]
fn too_many_items_for_their_places_is_a_hall_violation() {
    // Ten guards, nine posts, all different: a search needs exponentially many conflicts.
    let posts: Vec<String> = (1..=9).map(|i| format!("post{i}")).collect();
    let guards: Vec<Value> = (1..=10)
        .map(|i| json!({"name": format!("guard{i}"), "values": posts}))
        .collect();
    let names: Vec<String> = (1..=10).map(|i| format!("guard{i}")).collect();
    let start = Instant::now();
    let (p, a) = answer(json!({
        "choices": guards,
        "constraints": [
            {"name": "one guard per post", "all_different": names},
            {"name": "guard1 at the gate", "all": ["guard1=post1"]}
        ]
    }));
    let json = a.json(&p);
    assert!(a.impossible(), "{}", a.text(&p));
    assert_eq!(json["conflicting"]["by"], json!("harnais:hall"));
    assert_eq!(
        json["conflicting"]["constraints"],
        json!(["\"one guard per post\""])
    );
    assert_eq!(json["conflicting"]["choices"].as_array().unwrap().len(), 10);
    assert_eq!(json["conflicting"]["smallest"], json!(true));
    assert!(start.elapsed().as_secs() < 20, "{:?}", start.elapsed());
    let text = a.text(&p);
    assert!(text.starts_with("IMPOSSIBLE, proved (Hall violation checked by the Harnais)"));
    // One post more and they fit.
    let posts: Vec<String> = (1..=10).map(|i| format!("post{i}")).collect();
    let guards: Vec<Value> = (1..=10)
        .map(|i| json!({"name": format!("guard{i}"), "values": posts}))
        .collect();
    let (_, a) = answer(json!({"choices": guards, "constraints": [{"all_different": names}]}));
    assert!(a.solved());
}

#[test]
fn contradictory_parities_are_a_parity_argument() {
    // Lights in a ring, each switch flipping a light and its two neighbours; the switches
    // pressed must leave the lights in a parity no pressing can reach.
    let n = 12;
    let mut constraints = vec![];
    for light in 0..n {
        let of: Vec<String> = [light + n - 1, light, light + 1]
            .iter()
            .map(|s| format!("press{}", s % n))
            .collect();
        let odd = light != 0;
        constraints
            .push(json!({"name": format!("light {light}"), if odd { "odd" } else { "even" }: of}));
    }
    // Twelve is a multiple of three: lights 0, 1, 3, 4, 6, 7, 9, 10 together see every press
    // twice, so their parities must sum to even; seven odd ones and an even one do not.
    let (p, a) = answer(json!({ "constraints": constraints.clone() }));
    let json = a.json(&p);
    assert!(a.impossible(), "{}", a.text(&p));
    assert_eq!(json["conflicting"]["by"], json!("harnais:parity"));
    assert_eq!(json["conflicting"]["smallest"], json!(true));
    let named = strings(&json["conflicting"]["constraints"]);
    assert_eq!(named.len(), 8, "{}", a.text(&p));
    assert!(named.contains(&"\"light 0\"".to_string()));
    // The named lights alone have no solution, and every one of them is needed.
    let subset = |skip: Option<&String>| -> Vec<Value> {
        constraints
            .iter()
            .filter(|c| {
                let name = format!("\"{}\"", c["name"].as_str().unwrap());
                named.contains(&name) && Some(&name) != skip
            })
            .cloned()
            .collect()
    };
    assert!(
        every_solution(&json!({"constraints": subset(None)}))
            .0
            .is_empty()
    );
    for light in &named {
        let rest = json!({"constraints": subset(Some(light))});
        assert!(!every_solution(&rest).0.is_empty(), "{light}");
    }
    // With one light changed the system has solutions.
    constraints[0] = json!({"name": "light 0", "odd": ["press11", "press0", "press1"]});
    let (_, a) = answer(json!({"constraints": constraints, "solutions": 2}));
    assert!(a.solved());
}

#[test]
fn the_conflicting_set_names_only_what_conflicts() {
    let mut constraints = vec![];
    for i in 0..30 {
        constraints.push(json!({"name": format!("room {i} lit"), "any": [format!("torch{i}"), format!("lamp{i}")]}));
    }
    constraints.push(json!({"name": "no torches", "at_most": 0, "of": (0..30).map(|i| format!("torch{i}")).collect::<Vec<_>>()}));
    // Satisfied by every assignment: nothing to say about it.
    constraints.push(json!({"name": "lamps", "at_most": 30, "of": (0..30).map(|i| format!("lamp{i}")).collect::<Vec<_>>()}));
    constraints.push(json!({"name": "room 7 dark", "all": ["!lamp7"]}));
    let (p, a) = answer(json!({ "constraints": constraints }));
    let json = a.json(&p);
    assert!(a.impossible(), "{}", a.text(&p));
    let named: BTreeSet<String> = strings(&json["conflicting"]["constraints"])
        .into_iter()
        .collect();
    assert_eq!(
        named,
        BTreeSet::from([
            "\"room 7 lit\"".into(),
            "\"no torches\"".into(),
            "\"room 7 dark\"".into()
        ]),
        "{}",
        a.text(&p)
    );
    assert_eq!(json["conflicting"]["smallest"], json!(true));
}

/// A 4 × 4 Latin square with sub-squares: one choice per cell, values 1 to 4.
fn sudoku(givens: &[(usize, usize, u8)]) -> Value {
    let cell = |r: usize, c: usize| format!("r{r}c{c}");
    let choices: Vec<Value> = (0..16)
        .map(|i| json!({"name": cell(i / 4, i % 4), "values": ["1", "2", "3", "4"]}))
        .collect();
    let mut constraints = vec![];
    for k in 0..4 {
        let row: Vec<String> = (0..4).map(|c| cell(k, c)).collect();
        let col: Vec<String> = (0..4).map(|r| cell(r, k)).collect();
        let square: Vec<String> = (0..4)
            .map(|i| cell(k / 2 * 2 + i / 2, k % 2 * 2 + i % 2))
            .collect();
        constraints.push(json!({"name": format!("row {k}"), "all_different": row}));
        constraints.push(json!({"name": format!("column {k}"), "all_different": col}));
        constraints.push(json!({"name": format!("square {k}"), "all_different": square}));
    }
    let given: Vec<String> = givens
        .iter()
        .map(|&(r, c, v)| format!("{}={v}", cell(r, c)))
        .collect();
    constraints.push(json!({"name": "givens", "all": given}));
    json!({"choices": choices, "constraints": constraints, "solutions": 2})
}

#[test]
fn a_puzzle_with_one_answer_is_proved_to_have_one() {
    let (p, a) = answer(sudoku(&[
        (0, 1, 2),
        (1, 0, 3),
        (1, 3, 2),
        (2, 1, 1),
        (2, 2, 4),
        (3, 2, 2),
    ]));
    let json = a.json(&p);
    assert_eq!(a.solutions(), 1, "{}", a.text(&p));
    assert_eq!(json["no_other"]["proved"], json!(true), "{}", a.text(&p));
    assert!(a.text(&p).contains("NO OTHER SOLUTION, proved"));
    // Fewer givens: two answers at least, and the puzzle is not unique.
    let (p, a) = answer(sudoku(&[(0, 0, 1), (1, 1, 4)]));
    assert_eq!(a.solutions(), 2, "{}", a.text(&p));
    assert!(a.json(&p).get("no_other").is_none());
    // Givens that contradict a rule are named with that rule.
    let (p, a) = answer(sudoku(&[(2, 2, 1), (3, 3, 1)]));
    assert!(a.impossible());
    let named = strings(&a.json(&p)["conflicting"]["constraints"]);
    assert_eq!(named, ["\"square 3\"", "\"givens\""], "{}", a.text(&p));
}

#[test]
fn seeds_give_other_solutions() {
    let facts: Vec<String> = (0..12).map(|i| format!("chest{i}")).collect();
    let mut seen = BTreeSet::new();
    for seed in 0..12 {
        let (p, a) = answer(json!({
            "constraints": [{"name": "three chests", "exactly": 3, "of": facts}],
            "seed": seed
        }));
        assert!(a.solved());
        seen.insert(strings(&a.json(&p)["solutions"][0]["true"]));
    }
    assert!(seen.len() >= 4, "{seen:?}");
}

#[test]
fn the_switch_puzzle_reports_the_unique_solution_and_its_certificate() {
    // The four-switch example from the game studio asks for a second solution.
    let out = run(&json!({
        "maps": {"rang": {"links": [["1", "2"], ["2", "3"], ["3", "4"]]}},
        "constraints": [{
            "for": {"l": "rang"}, "name": "allumée",
            "odd": ["inter{l}", {"for": {"v": "rang near {l}"}, "each": "inter{v}"}]
        }],
        "solutions": 2
    }));
    let reply = out.structured.unwrap();
    assert_eq!(reply["status"], "solved");
    assert_eq!(reply["counts"]["total"], 1);
    assert_eq!(reply["solutions"][0]["true"], json!(["inter1", "inter4"]));
    assert_eq!(reply["no_other"]["proved"], true);
    assert_eq!(reply["no_other"]["by"], "harnais:rup");
    assert!(out.text.contains("NO OTHER SOLUTION, proved"));
}

#[test]
fn beyond_the_harnais_bounds_the_refutation_is_replayed() {
    // Each link adds one variable after step0. The checker accepts 96 variables.
    for (links, checker) in [(95, "harnais:rup"), (96, "rup-replay"), (150, "rup-replay")] {
        let mut constraints = vec![json!({"name": "start", "all": ["step0"]})];
        for i in 0..links {
            constraints.push(json!({
                "name": format!("link {i}"),
                "if": [format!("step{i}")],
                "then": [format!("step{}", i + 1)]
            }));
        }
        constraints.push(json!({"name": "end", "all": [format!("!step{links}")]}));
        let (p, a) = answer(json!({ "constraints": constraints }));
        assert!(a.impossible(), "{}", a.text(&p));
        let proof = &a.json(&p)["conflicting"];
        assert_eq!(proof["proved"], true, "{links} links");
        assert_eq!(proof["by"], checker, "{links} links");
        assert_eq!(
            proof["constraints"].as_array().unwrap().len(),
            links + 2,
            "{links} links"
        );
    }
}

#[test]
fn a_constraint_that_cannot_hold_is_named_alone() {
    let (p, a) = answer(json!({"constraints": [
        {"name": "fine", "any": ["a", "b"]},
        {"name": "too many", "at_least": 3, "of": ["a", "b"]}
    ]}));
    let json = a.json(&p);
    assert!(a.impossible());
    assert_eq!(json["conflicting"]["by"], json!("evident"));
    assert_eq!(json["conflicting"]["constraints"], json!(["\"too many\""]));
}

#[test]
fn requests_are_refused_with_what_to_change() {
    for (request, says) in [
        (json!([]), "a JSON object"),
        (json!({"constraint": []}), "unknown field \"constraint\""),
        (
            json!({"constraints": [{"any": ["boss=crypt"]}]}),
            "\"boss\" in \"boss=crypt\" is not a declared choice",
        ),
        (
            json!({"choices": [{"name": "boss", "values": ["crypt"]}], "constraints": [{"any": ["boss=tower"]}]}),
            "\"tower\" is not a value of \"boss\" (its values: crypt)",
        ),
        (
            json!({"choices": [{"name": "boss", "values": ["crypt"]}], "constraints": [{"any": ["boss"]}]}),
            "\"boss\" is a choice: write \"boss=<one of its values>\"",
        ),
        (
            json!({"constraints": [{"any": ["a"], "all": ["b"]}]}),
            "give exactly one of",
        ),
        (
            json!({"constraints": [{"if": ["a"]}]}),
            "\"then\" (all of them hold) or \"then_any\"",
        ),
        (
            json!({"constraints": [{"at_most": 1}]}),
            "counts the literals listed in \"of\"",
        ),
        (
            json!({"constraints": [{"at_most": 1, "of": ["a"], "then": ["b"]}]}),
            "\"then\" does not go with \"at_most\"",
        ),
        (
            json!({"constraints": [{"any": ["a=b=c"]}]}),
            "is not a declared choice",
        ),
        (
            json!({"constraints": [{"any": [""]}]}),
            "a name cannot be empty",
        ),
        (
            json!({"choices": [{"name": "x", "values": []}]}),
            "its values are a list of 1 to",
        ),
        (
            json!({"choices": [{"name": "x", "values": ["a", "a"]}]}),
            "the value \"a\" is listed twice",
        ),
        (
            json!({"solutions": 21}),
            "\"solutions\" is a whole number from 1 to 20",
        ),
        (json!({"minimize": ["a"], "maximize": ["b"]}), "not both"),
        (
            json!({"choices": {"x": ["a"]}, "constraints": [{"all_different": ["y"]}]}),
            "\"y\" is not a declared choice",
        ),
    ] {
        let outcome = run(&request);
        assert!(outcome.invalid_arguments, "{request}");
        assert!(outcome.text.contains(says), "{request}: {}", outcome.text);
    }
    // Choices also read as a map, and names are trimmed.
    let (_, a) = answer(
        json!({"choices": {"door": ["open", "shut"]}, "constraints": [{"all": [" ! door = open "]}]}),
    );
    assert!(a.solved());
}

#[test]
fn the_tool_answers_through_the_harness_boundary() {
    let call = |arguments: Value| {
        futures::executor::block_on(ConstraintTool.call(&ToolCall {
            id: "c".into(),
            name: TOOL.into(),
            arguments,
        }))
    };
    let out = call(json!({
        "choices": [{"name": "boss_room", "values": ["crypt", "tower", "hall"]}],
        "constraints": [
            {"name": "not at the entrance", "all": ["!boss_room=hall"]},
            {"name": "key before boss", "if": ["boss_room=tower"], "then": ["key_in_crypt"]},
            {"name": "no key", "all": ["!key_in_crypt"]}
        ],
        "solutions": 2
    }));
    assert!(out.refused.is_none() && !out.invalid_arguments);
    assert!(
        out.text
            .starts_with("SOLUTION, checked against every constraint:"),
        "{}",
        out.text
    );
    assert!(out.text.contains("boss_room = crypt"));
    assert!(
        out.text.contains("NO OTHER SOLUTION, proved"),
        "{}",
        out.text
    );
    assert_eq!(out.structured.as_ref().unwrap()["status"], json!("solved"));
    let wrong = futures::executor::block_on(ConstraintTool.call(&ToolCall {
        id: "c".into(),
        name: "other".into(),
        arguments: json!({}),
    }));
    assert!(wrong.refused.is_some());
    assert_eq!(ConstraintTool.declarations()[0].tool, TOOL);
}

/// What the model is told is what the reader takes: every field of the schema, no other, and
/// the example of the description as it stands.
#[test]
fn the_tool_is_described_as_it_reads() {
    let spec = spec();
    let keys = |v: &Value| -> BTreeSet<String> { v.as_object().unwrap().keys().cloned().collect() };
    let fields = &spec.parameters["properties"];
    assert_eq!(keys(fields), FIELDS.map(String::from).into());
    let request = json!({
        "sets": {"r": [["u", 1], ["v", 2]]},
        "maps": {"m": {"grid": [3, 2]}, "l": {"links": [["u", "v"]], "places": ["w"]}},
        "choices": [{"for": {"r": "r"}, "where": "{r} != w", "name": "c{r}", "values": ["1", "2"]}],
        "numbers": [{"for": {"r": "r"}, "where": ["{r} != w"], "name": "n{r}", "min": "0", "max": 9}],
        "constraints": [
            {"name": "named", "for": {"r,k": "r"}, "where": "{k} > 1", "any": ["f{r}"]},
            {"all": ["f_0,0"]},
            {"if": ["fu"], "then": ["fv"]},
            {"if": ["fu"], "then_any": ["fv"]},
            {"if": ["fu"], "at_least": "1", "at_most": 2, "of": ["cu=1", "cv=1", "fv"]},
            {"exactly": 4, "of": ["nu", "-nv"]},
            {"all_different": ["cu", "cv"]},
            {"of": ["cu", "cv"], "allowed": [["1", "2"]]},
            {"odd": ["fu", "fv", "f_0,0"]},
            {"even": ["fu", "fv"]},
            {"connected": "m", "places": "f_{p}", "links": "d_{a}_{b}", "from": "0,0"},
            {"apart": [{"x": "nu", "w": 2}, {"x": "nv", "w": 2, "if": "fu"}], "gap": 1}
        ],
        "maximize": ["nu", {"for": {"p": "m"}, "each": "2*f_{p}"}],
        "solutions": 2, "differ": 2, "seed": 1,
        "draw": {"map": "m", "as": [[".", "f_{p}"]], "else": "#"}, "show": ["n*"]
    });
    let (p, a) = answer(request.clone());
    assert!(a.solved(), "{}", a.text(&p));
    for list in ["choices", "numbers", "constraints"] {
        let used = request[list].as_array().unwrap().iter().flat_map(&keys);
        let told = keys(&fields[list]["items"]["properties"]);
        assert_eq!(used.collect::<BTreeSet<_>>(), told, "{list}");
    }
    assert_eq!(keys(&fields["draw"]["properties"]), keys(&request["draw"]));
    // The example: a cave, drawn.
    let from = spec.description.find("{\"maps\"").unwrap();
    let example: Value = serde_json::from_str(&spec.description[from..]).unwrap();
    let outcome = run(&example);
    println!("{}", outcome.text);
    assert!(outcome.text.starts_with("SOLUTION"), "{}", outcome.text);
    let drawing = outcome.structured.unwrap()["solutions"][0]["drawing"].clone();
    let drawing = drawing.as_str().unwrap();
    assert_eq!(drawing.matches('$').count(), 4);
    assert_eq!(drawing.lines().count(), 14);
}

#[test]
fn a_hard_request_ends_within_its_limits_without_a_claim() {
    // Random 3-SAT near the threshold, larger than the lookahead's range.
    let mut rng = Rng(42);
    let vars = 300;
    let constraints: Vec<Value> = (0..vars * 426 / 100)
        .map(|_| {
            let lits: Vec<String> = (0..3)
                .map(|_| {
                    let v = rng.below(vars);
                    if rng.flip() {
                        format!("x{v}")
                    } else {
                        format!("!x{v}")
                    }
                })
                .collect();
            json!({"any": lits})
        })
        .collect();
    let start = Instant::now();
    let (p, a) = answer(json!({ "constraints": constraints }));
    let took = start.elapsed();
    println!("{took:?}: {}", a.text(&p).lines().next().unwrap_or(""));
    // Whatever the outcome, nothing unchecked is claimed.
    let json = a.json(&p);
    match json["status"].as_str().unwrap() {
        "solved" => assert!(a.solutions() == 1),
        "impossible" => assert_eq!(json["conflicting"]["proved"], json!(true)),
        _ => assert!(
            a.text(&p).starts_with("UNKNOWN") || a.text(&p).starts_with("NO SOLUTION FOUND")
        ),
    }
    assert!(a.conflicts <= BUDGET.conflicts);
}

#[test]
fn a_large_count_costs_little_and_a_request_too_large_is_refused() {
    let facts = |n: usize| -> Vec<String> { (0..n).map(|i| format!("f{i}")).collect() };
    let written = |p: &Problem| -> usize {
        let groups = Compiled::new(p).groups;
        groups.iter().map(|g| g.written.clauses.len()).sum()
    };
    // Sixteen million clauses with a sequential counter.
    let (p, a) = answer(json!({
        "constraints": [{"name": "half", "at_least": 2000, "of": facts(4000)}],
        "minimize": facts(4000)
    }));
    assert!(a.solved(), "{}", a.text(&p));
    assert_eq!(a.best.as_ref().unwrap().0, 2000);
    assert_eq!(a.json(&p)["best"]["proof"]["proved"], json!(true));
    assert!(written(&p) < 10_000);
    let (p, a) = answer(json!({"constraints": [
        {"name": "many", "at_least": 20_000, "of": facts(60_000)},
        {"name": "few", "at_most": 19_999, "of": facts(60_000)}
    ]}));
    assert!(a.impossible(), "{}", a.text(&p));
    assert!(written(&p) < 130_000);
    // Within the limits on names and literals, and still too large.
    let outcome = run(&json!({"constraints": [
        {"any": ["f0"]},
        {"name": "all to all", "if": facts(30_000), "then": facts(30_000)}
    ]}));
    assert!(outcome.invalid_arguments);
    let says = "constraint 2 (\"all to all\") weighs most";
    assert!(outcome.text.contains(says), "{}", outcome.text);
}

fn crowd(choices: usize, values: usize) -> Value {
    let values: Vec<String> = (0..values).map(|i| format!("place{i}")).collect();
    let names: Vec<String> = (0..choices).map(|i| format!("item{i}")).collect();
    let choices: Vec<Value> = names
        .iter()
        .map(|n| json!({"name": n, "values": values}))
        .collect();
    json!({"choices": choices, "constraints": [{"name": "apart", "all_different": names}]})
}

#[test]
fn too_many_items_are_counted_beyond_the_harnais_bounds() {
    for n in [11, 17, 30, 200] {
        let (p, a) = answer(crowd(n, n - 1));
        let json = a.json(&p);
        assert!(a.impossible(), "{n}: {}", a.text(&p));
        assert_eq!(json["conflicting"]["by"], json!("hall-count"));
        assert_eq!(json["conflicting"]["constraints"], json!(["\"apart\""]));
        assert_eq!(json["conflicting"]["choices"].as_array().unwrap().len(), n);
        assert!(answer(crowd(n, n)).1.solved());
    }
}

/// Against every subset: one is found exactly when there is one, and it is minimal.
#[test]
fn a_counted_crowd_exists_and_none_of_it_can_be_dropped() {
    let mut rng = Rng(2027);
    let (mut crowded, mut roomy) = (0, 0);
    for _ in 0..2_000 {
        let n = 2 + rng.below(6) as usize;
        let choices: Vec<Value> = (0..n)
            .map(|i| {
                let mut values: Vec<String> = (0..6)
                    .filter(|_| rng.below(3) == 0)
                    .map(|v| format!("v{v}"))
                    .collect();
                if values.is_empty() {
                    values.push("v0".into());
                }
                json!({"name": format!("c{i}"), "values": values})
            })
            .collect();
        let p = Problem::parse(&json!({ "choices": choices })).unwrap();
        let all: Vec<usize> = (0..n).collect();
        let too_few = |bits: u32| {
            let set: Vec<usize> = all.iter().copied().filter(|c| bits >> c & 1 == 1).collect();
            p.is_crowded(&set)
        };
        let found = p.crowded(&all, &mut u64::MAX.clone());
        assert_eq!(found.is_some(), (0..1u32 << n).any(too_few));
        if let Some(set) = found {
            let whole = set.iter().fold(0u32, |m, c| m | 1 << c);
            assert!((0..1u32 << n).all(|b| b & !whole != 0 || b == whole || !too_few(b)));
            crowded += 1;
        } else {
            roomy += 1;
        }
        assert_eq!(p.crowded(&all, &mut 0), None);
    }
    assert!(crowded > 200 && roomy > 200, "{crowded} {roomy}");
}

#[test]
fn with_an_objective_no_other_solution_is_said_only_of_those_as_good() {
    // `a` alone is another solution, only worse.
    let (p, a) = answer(json!({
        "constraints": [{"name": "one", "any": ["a", "b"]}], "minimize": ["a"], "solutions": 5
    }));
    let (text, json) = (a.text(&p), a.json(&p));
    assert_eq!(a.solutions(), 1);
    assert!(text.contains("NO OTHER SOLUTION AS GOOD, proved"), "{text}");
    assert_eq!(json["no_other"]["cost_at_most"], json!(0));
    // One solution at any cost: the proof does without the bound, and the claim is plain.
    let (p, a) = answer(json!({
        "constraints": [{"name": "both", "all": ["a", "b"]}], "minimize": ["a"], "solutions": 2
    }));
    let (text, json) = (a.text(&p), a.json(&p));
    assert!(text.contains("NO OTHER SOLUTION, proved"), "{text}");
    assert!(json["no_other"].get("cost_at_most").is_none());
}

/// `n + 4` parities of five facts out of `n`, right sides at random: contradictory but for
/// one draw in sixteen.
fn parities(n: u64, rng: &mut Rng) -> Vec<Value> {
    (0..n + 4)
        .map(|i| {
            let mut facts = BTreeSet::new();
            while facts.len() < 5 {
                facts.insert(rng.below(n));
            }
            let of: Vec<String> = facts.iter().map(|f| format!("f{f}")).collect();
            json!({"name": format!("p{i}"), if rng.flip() { "odd" } else { "even" }: of})
        })
        .collect()
}

#[test]
fn contradictory_parities_are_summed_beyond_the_harnais_bounds() {
    let mut rng = Rng(31);
    let mut summed = 0;
    for n in [60, 60, 100, 100, 400] {
        let (p, a) = answer(json!({ "constraints": parities(n, &mut rng) }));
        if a.solved() {
            continue;
        }
        let json = a.json(&p);
        assert!(a.impossible(), "{}", a.text(&p));
        assert_eq!(json["conflicting"]["smallest"], json!(true));
        summed += usize::from(json["conflicting"]["by"] == json!("parity-sum"));
    }
    assert!(summed >= 3, "{summed}");
}

/// Small systems with facts set outright and negated literals, against every assignment.
#[test]
fn summed_parities_contradict_and_none_of_them_can_be_dropped() {
    let mut rng = Rng(808);
    let (mut against, mut consistent) = (0, 0);
    for _ in 0..1_500 {
        let literal = |rng: &mut Rng| {
            let sign = if rng.flip() { "!" } else { "" };
            format!("{sign}f{}", rng.below(6))
        };
        let constraints: Vec<Value> = (0..3 + rng.below(6))
            .map(|i| {
                // A fact may come twice in one constraint.
                let of: Vec<String> = (0..1 + rng.below(4)).map(|_| literal(&mut rng)).collect();
                let kind = ["odd", "even", "all"][rng.below(3) as usize];
                json!({"name": format!("c{i}"), kind: of})
            })
            .collect();
        let p = Problem::parse(&json!({ "constraints": constraints.clone() })).unwrap();
        let possible = |set: &[usize]| {
            let kept: Vec<&Value> = set.iter().map(|&i| &constraints[i]).collect();
            !every_solution(&json!({ "constraints": kept })).0.is_empty()
        };
        let all: Vec<usize> = (0..constraints.len()).collect();
        let found = p.odd_ones(&mut u64::MAX.clone());
        assert_eq!(found.is_none(), possible(&all), "{constraints:?}");
        let Some((set, smallest)) = found else {
            consistent += 1;
            continue;
        };
        against += 1;
        assert!(smallest && !possible(&set));
        for &i in &set {
            let rest: Vec<usize> = set.iter().copied().filter(|&j| j != i).collect();
            assert!(possible(&rest), "{constraints:?} {set:?} without {i}");
        }
        // Short of work, nothing is said, or not that the set is the smallest one.
        let mut short = 0;
        while p.odd_ones(&mut short.clone()).is_none() {
            short += 1;
        }
        let (set, smallest) = p.odd_ones(&mut short.clone()).unwrap();
        assert!(!possible(&set));
        assert!(!smallest || set.len() == 1, "{constraints:?}");
    }
    assert!(against > 200 && consistent > 200, "{against} {consistent}");
}

#[test]
fn a_parity_over_a_choice_is_left_to_the_clauses() {
    // The values of a choice exclude each other: a parity argument over them alone would
    // name too little.
    let (p, a) = answer(json!({
        "choices": [{"name": "door", "values": ["open", "shut"]}],
        "constraints": [{"name": "both", "even": ["door=open", "door=shut"]}]
    }));
    assert!(p.odd_ones(&mut u64::MAX.clone()).is_none());
    assert!(a.impossible(), "{}", a.text(&p));
    assert_eq!(a.json(&p)["conflicting"]["choices"], json!(["door"]));
}
