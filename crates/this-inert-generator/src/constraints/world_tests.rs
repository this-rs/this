//! Maps, numbers, sums, blocks and templates, against a reading of the request that shares
//! nothing with the module but its JSON.
use super::*;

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
    fn one<'a>(&mut self, of: &[&'a str]) -> &'a str {
        of[self.below(of.len() as u64) as usize]
    }
}

fn answer(request: &Value) -> (Problem, Answer) {
    let p = Problem::parse(request).unwrap_or_else(|e| panic!("{e}: {request}"));
    let a = p.solve();
    (p, a)
}

/// Values of everything by name: 0 or 1 for a fact, the number, or the index of the value of
/// a choice.
type World = BTreeMap<String, i64>;

fn list(v: &Value) -> Vec<&str> {
    v.as_array()
        .map(|a| a.iter().map(|x| x.as_str().unwrap()).collect())
        .unwrap_or_default()
}

fn value_of(request: &Value, choice: &str, i: i64) -> String {
    let c = request["choices"].as_array().unwrap().iter();
    let c = c.into_iter().find(|c| c["name"] == choice).unwrap();
    c["values"][i as usize].as_str().unwrap().to_string()
}

fn holds(request: &Value, w: &World, l: &str) -> bool {
    if let Some(rest) = l.strip_prefix('!') {
        return !holds(request, w, rest);
    }
    for (op, test) in [
        (">=", (|a, b| a >= b) as fn(i64, i64) -> bool),
        ("<=", |a, b| a <= b),
        (">", |a, b| a > b),
        ("<", |a, b| a < b),
    ] {
        if let Some((n, v)) = l.split_once(op) {
            return test(w[n], v.parse().unwrap());
        }
    }
    match l.split_once('=') {
        None => w[l] == 1,
        Some((n, v)) => match v.parse::<i64>() {
            Ok(v) => w[n] == v,
            Err(_) => value_of(request, n, w[n]) == v,
        },
    }
}

fn total(request: &Value, w: &World, of: &Value) -> i64 {
    let one = |t: &str| {
        let (k, t) = match t.split_once('*') {
            Some((k, t)) => (k.parse().unwrap(), t),
            None => match t.strip_prefix('-') {
                Some(t) => (-1, t),
                None => (1, t),
            },
        };
        k * if t.starts_with('n') && !t.contains(['=', '<', '>']) {
            w[t]
        } else {
            i64::from(holds(request, w, t))
        }
    };
    list(of).into_iter().map(one).sum()
}

fn meets(request: &Value, w: &World, c: &Value) -> bool {
    let every = |v: &Value| list(v).into_iter().all(|l| holds(request, w, l));
    if let Some(boxes) = c.get("apart").and_then(Value::as_array) {
        let size = |v: &Value| v.as_i64().unwrap_or_else(|| w[v.as_str().unwrap()]);
        let gap = c.get("gap").map_or(0, |g| g.as_i64().unwrap());
        let here: Vec<&Value> = boxes
            .iter()
            .filter(|b| {
                b.get("if")
                    .is_none_or(|l| holds(request, w, l.as_str().unwrap()))
            })
            .collect();
        return (0..here.len()).all(|i| {
            (0..i).all(|j| {
                [("x", "w"), ("y", "h")].iter().any(|(at, by)| {
                    let (a, b) = (here[i], here[j]);
                    if a.get(at).is_none() {
                        return false;
                    }
                    let (p, q) = (size(&a[at]), size(&b[at]));
                    p + size(&a[by]) + gap <= q || q + size(&b[by]) + gap <= p
                })
            })
        });
    }
    if let Some(map) = c.get("connected") {
        let map = &request["maps"][map.as_str().unwrap()];
        let links: Vec<(&str, &str)> = map["links"]
            .as_array()
            .unwrap()
            .iter()
            .map(|l| (l[0].as_str().unwrap(), l[1].as_str().unwrap()))
            .collect();
        let used = |p: &str| holds(request, w, &c["places"].as_str().unwrap().replace("{p}", p));
        let open = |a: &str, b: &str| {
            c.get("links").is_none_or(|l| {
                let l = l.as_str().unwrap().replace("{a}", a).replace("{b}", b);
                holds(request, w, &l)
            })
        };
        let places: BTreeSet<&str> = links
            .iter()
            .flat_map(|l| [l.0, l.1])
            .filter(|p| used(p))
            .collect();
        let Some(first) = places.first() else {
            return true;
        };
        let first = c.get("from").map_or(*first, |f| f.as_str().unwrap());
        if !places.contains(first) {
            return false;
        }
        let mut reached = BTreeSet::from([first]);
        loop {
            let before = reached.len();
            for &(a, b) in &links {
                if places.contains(a) && places.contains(b) && open(a, b) {
                    if reached.contains(a) {
                        reached.insert(b);
                    } else if reached.contains(b) {
                        reached.insert(a);
                    }
                }
            }
            if reached.len() == before {
                return reached == places;
            }
        }
    }
    if let Some(rows) = c.get("allowed").and_then(Value::as_array) {
        let now: Vec<String> = list(&c["of"])
            .into_iter()
            .map(|ch| value_of(request, ch, w[ch]))
            .collect();
        return rows.iter().any(|r| list(r) == now);
    }
    if let Some(any) = c.get("any") {
        return list(any).into_iter().any(|l| holds(request, w, l));
    }
    if let Some(all) = c.get("all") {
        return every(all);
    }
    if c.get("if").is_some_and(|w| !every(w)) {
        return true;
    }
    if let Some(then) = c.get("then") {
        return every(then);
    }
    let n = total(request, w, &c["of"]);
    let k = |k: &str| c.get(k).map(|k| k.as_i64().unwrap());
    k("at_most").is_none_or(|k| n <= k)
        && k("at_least").is_none_or(|k| n >= k)
        && k("exactly").is_none_or(|k| n == k)
}

/// Every world of a request over the facts given.
fn worlds(request: &Value, facts: &[&str]) -> Vec<World> {
    let mut all = vec![World::new()];
    let mut over = |name: &str, values: std::ops::RangeInclusive<i64>| {
        let old = std::mem::take(&mut all);
        for w in old {
            for v in values.clone() {
                let mut w = w.clone();
                w.insert(name.to_string(), v);
                all.push(w);
            }
        }
    };
    for f in facts {
        over(f, 0..=1);
    }
    for c in request["choices"].as_array().into_iter().flatten() {
        let n = c["values"].as_array().unwrap().len() as i64;
        over(c["name"].as_str().unwrap(), 0..=n - 1);
    }
    for n in request["numbers"].as_array().into_iter().flatten() {
        let (min, max) = (n["min"].as_i64().unwrap(), n["max"].as_i64().unwrap());
        over(n["name"].as_str().unwrap(), min..=max);
    }
    all.retain(|w| {
        let mut constraints = request["constraints"].as_array().into_iter().flatten();
        constraints.all(|c| meets(request, w, c))
    });
    all
}

/// The world a solution describes; facts it does not speak of are left out.
fn described(request: &Value, solution: &Value) -> World {
    let mut w = World::new();
    for (key, v) in [("true", 1), ("false", 0)] {
        w.extend(list(&solution[key]).into_iter().map(|f| (f.to_string(), v)));
    }
    for (name, v) in solution["choices"].as_object().into_iter().flatten() {
        let c = request["choices"].as_array().unwrap().iter();
        let c = c.into_iter().find(|c| c["name"] == *name).unwrap();
        let i = c["values"].as_array().unwrap().iter().position(|x| x == v);
        w.insert(name.clone(), i.unwrap() as i64);
    }
    for (name, v) in solution["numbers"].as_object().into_iter().flatten() {
        w.insert(name.clone(), v.as_i64().unwrap());
    }
    w
}

fn random_request(rng: &mut Rng) -> Value {
    const FACTS: [&str; 4] = ["a", "b", "c", "d"];
    let choices = json!([
        {"name": "tile", "values": ["sand", "sea", "wood"]},
        {"name": "next", "values": ["sand", "sea"]}
    ]);
    let low = rng.below(5) as i64 - 3;
    let numbers = json!([
        {"name": "n1", "min": low, "max": low + rng.below(4) as i64},
        {"name": "n2", "min": -1, "max": rng.below(4)}
    ]);
    let literal = |rng: &mut Rng| {
        let sign = rng.one(&["", "!"]);
        match rng.below(5) {
            0 => format!("{sign}tile={}", rng.one(&["sand", "sea", "wood"])),
            1 | 2 => format!(
                "{sign}{}{}{}",
                rng.one(&["n1", "n2"]),
                rng.one(&[">=", "<=", "=", ">", "<"]),
                rng.below(8) as i64 - 4
            ),
            _ => format!("{sign}{}", rng.one(&FACTS)),
        }
    };
    let literals =
        |rng: &mut Rng, n: u64| -> Vec<String> { (0..n).map(|_| literal(rng)).collect() };
    let constraints: Vec<Value> = (0..1 + rng.below(4))
        .map(|_| match rng.below(9) {
            0..=3 => {
                let of: Vec<String> = (0..1 + rng.below(4))
                    .map(|_| match rng.below(4) {
                        0 => rng.one(&["n1", "n2", "-n1", "-n2"]).to_string(),
                        1 => format!("{}*{}", rng.below(7) as i64 - 3, rng.one(&["n1", "n2"])),
                        2 => format!("{}*{}", rng.below(9) as i64 - 4, literal(rng)),
                        _ => literal(rng),
                    })
                    .collect();
                let mut c = json!({ "of": of });
                let plain = of.iter().all(|t| {
                    !t.contains('*') && !t.trim_start_matches('-').starts_with('n')
                        || t.contains(['<', '>', '=']) && !t.contains('*')
                });
                let k = rng.below(9) as i64 - if plain { 0 } else { 4 };
                match rng.below(4) {
                    0 => c["at_most"] = json!(k),
                    1 => c["at_least"] = json!(k),
                    2 => c["exactly"] = json!(k),
                    _ => {
                        c["at_least"] = json!(k);
                        c["at_most"] = json!(k + rng.below(3) as i64);
                    }
                }
                if rng.below(3) == 0 {
                    let n = 1 + rng.below(2);
                    c["if"] = json!(literals(rng, n));
                }
                c
            }
            4 => {
                let axes = rng.flip();
                let mut block = |x: &str, y: &str| {
                    let mut b = json!({"x": x, "w": 1 + rng.below(2)});
                    if axes {
                        b["y"] = if rng.flip() {
                            json!(y)
                        } else {
                            json!(rng.below(3))
                        };
                        b["h"] = json!(1 + rng.below(2));
                    }
                    if rng.below(3) == 0 {
                        b["if"] = json!(literal(rng));
                    }
                    b
                };
                let mut blocks = vec![block("n1", "n2"), block("n2", "n1")];
                if rng.flip() {
                    let mut fixed = json!({"x": 1, "w": "n2"});
                    if axes {
                        (fixed["y"], fixed["h"]) = (json!(0), json!(1));
                    }
                    blocks.push(fixed);
                }
                json!({"apart": blocks, "gap": rng.below(2)})
            }
            5 | 6 => {
                let mut c = json!({"connected": "castle", "places": rng.one(&["{p}", "!{p}"])});
                if rng.flip() {
                    c["from"] = json!(rng.one(&FACTS));
                }
                if rng.below(3) == 0 {
                    c["links"] = json!("way_{a}{b}");
                }
                c
            }
            7 => {
                let rows: Vec<Value> = (0..1 + rng.below(4))
                    .map(|_| json!([rng.one(&["sand", "sea", "wood"]), rng.one(&["sand", "sea"])]))
                    .collect();
                json!({"of": ["tile", "next"], "allowed": rows})
            }
            _ => {
                let (n, m) = (1 + rng.below(3), 1 + rng.below(2));
                json!({"if": literals(rng, m), "then": literals(rng, n)})
            }
        })
        .collect();
    json!({
        "maps": {"castle": {"links": [["a", "b"], ["b", "c"], ["c", "d"], ["a", "c"]]}},
        "choices": choices, "numbers": numbers, "constraints": constraints, "seed": rng.below(9)
    })
}

/// Small worlds by the thousand: solved exactly when one exists, every solution listed is one,
/// the best is the best, no other means no other, and none of a conflict can be dropped.
#[test]
fn small_worlds_match_going_through_all_of_them() {
    const FACTS: [&str; 8] = ["a", "b", "c", "d", "way_ab", "way_bc", "way_cd", "way_ac"];
    let mut rng = Rng(20_261_227);
    let (mut solved, mut impossible, mut best, mut derived, mut alone) = (0, 0, 0, 0, 0);
    let (mut added, mut floors) = (0, 0);
    let rounds = if cfg!(debug_assertions) { 150 } else { 2_000 };
    for round in 0..rounds {
        let mut request = random_request(&mut rng);
        if round % 4 == 1 {
            let key = rng.one(&["minimize", "maximize"]);
            let weight = rng.below(5) as i64 - 2;
            request[key] = json!(["n1", format!("{weight}*n2"), "2*a", "-3*tile=sea"]);
        }
        if round % 4 == 2 {
            request["solutions"] = json!(4);
            request["differ"] = json!(1 + rng.below(3));
        }
        let ways = request.to_string().contains("way_");
        // Every constraint may speak of facts that are then given in the solution.
        let truth = worlds(&request, &FACTS[..if ways { 8 } else { 4 }]);
        let (p, a) = answer(&request);
        let json = a.json(&p);
        if truth.is_empty() {
            impossible += 1;
            assert!(a.impossible(), "{request}\n{}", a.text(&p));
            derived += usize::from(json["conflicting"]["by"] == json!("derived-replay"));
            added += usize::from(json["conflicting"]["by"] == json!("linear-sum"));
            assert_eq!(json["conflicting"]["smallest"], json!(true), "{request}");
            // The constraints named, alone, still cannot hold; without any one, they can.
            let named: Vec<usize> = list(&json["conflicting"]["constraints"])
                .iter()
                .map(|n| n.trim_start_matches('#').parse::<usize>().unwrap() - 1)
                .collect();
            let only = |keep: &[usize]| {
                let mut r = request.clone();
                let all = request["constraints"].as_array().unwrap();
                r["constraints"] = keep.iter().map(|&i| all[i].clone()).collect();
                !worlds(&r, &FACTS[..if ways { 8 } else { 4 }]).is_empty()
            };
            assert!(!only(&named), "{request} {named:?}");
            for i in 0..named.len() {
                let mut less = named.clone();
                less.remove(i);
                assert!(only(&less), "{request} {named:?} without {i}");
            }
            continue;
        }
        solved += 1;
        assert!(a.solved(), "{request}\n{}", a.text(&p));
        let agrees = |w: &World, s: &World| s.iter().all(|(k, v)| w[k] == *v);
        let listed: Vec<World> = json["solutions"]
            .as_array()
            .unwrap()
            .iter()
            .map(|s| described(&request, s))
            .collect();
        for s in &listed {
            assert!(truth.iter().any(|w| agrees(w, s)), "{request} {s:?}");
        }
        for (key, sign) in [("minimize", 1), ("maximize", -1)] {
            if let Some(of) = request.get(key) {
                let least = truth.iter().map(|w| sign * total(&request, w, of)).min();
                assert_eq!(
                    json["best"]["value"],
                    json!(sign * least.unwrap()),
                    "{request}"
                );
                assert_eq!(json["best"]["proof"]["proved"], json!(true), "{request}");
                best += 1;
                // Added up, the constraints never show more than there is.
                let cost = json["best"]["cost"].as_i64().unwrap();
                let shown = Tally::new(&p).climb(cost + 5, 40, &mut 1_000_000);
                let floor = shown.map_or(0, |s| s.cost);
                assert!(floor <= cost, "{request}: {floor} over {cost}");
                floors += usize::from(floor == cost && cost > 0);
            }
        }
        if let Some(d) = request.get("differ").and_then(Value::as_i64) {
            let apart =
                |a: &World, b: &World| a.iter().filter(|(k, v)| b[*k] != **v).count() as i64;
            for (i, s) in listed.iter().enumerate() {
                assert!(listed[..i].iter().all(|t| apart(s, t) >= d), "{request}");
            }
            if json["no_other"]["proved"] == json!(true) {
                alone += 1;
                let new = |w: &World| listed.iter().all(|s| apart(s, w) >= d);
                assert!(!truth.iter().any(new), "{request}");
            } else {
                assert_eq!(listed.len(), 4);
            }
        }
    }
    assert!(
        [
            solved / 5,
            impossible / 5,
            best / 3,
            derived / 3,
            2 * alone,
            2 * added,
            2 * floors
        ]
        .iter()
        .all(|&n| cfg!(debug_assertions) || n > rounds / 50),
        "{solved} {impossible} {best} {derived} {alone} {added} {floors}"
    );
}

/// Where a search would have to count its way through, adding up settles it: the bound, the
/// proof and what is left open are as they should be.
#[test]
fn constraints_added_up_settle_what_a_search_cannot() {
    // Forty items, one of three shelves each, and room for thirty-nine.
    let (p, a) = answer(&json!({
        "sets": {"item": "1..40", "shelf": [["low", 12], ["mid", 13], ["top", 14]]},
        "choices": [{"for": {"i": "item"}, "name": "at{i}", "values": ["low", "mid", "top"]}],
        "constraints": [{"name": "room", "for": {"s,n": "shelf"}, "at_most": "{n}",
                         "of": [{"for": {"i": "item"}, "each": "at{i}={s}"}]}]
    }));
    let conflict = &a.json(&p)["conflicting"];
    assert!(a.impossible(), "{}", a.text(&p));
    assert_eq!(conflict["by"], json!("linear-sum"));
    assert_eq!(conflict["constraints"].as_array().unwrap().len(), 3);
    assert_eq!(conflict["choices"].as_array().unwrap().len(), 40);
    // Twelve people, twelve posts: the cheapest assignment, against going through them all
    // place by place.
    let cost = |i: usize, j: usize| ((i * 7 + 3) * (j * 11 + 5) + i * j * j) % 37 + 1;
    let mut least = BTreeMap::from([(0usize, 0usize)]);
    for i in 0..12 {
        let mut next: BTreeMap<usize, usize> = BTreeMap::new();
        for (&taken, &paid) in &least {
            for j in (0..12).filter(|j| taken >> j & 1 == 0) {
                let best = next.entry(taken | 1 << j).or_insert(usize::MAX);
                *best = (*best).min(paid + cost(i, j));
            }
        }
        least = next;
    }
    let costs: Vec<String> = (0..144)
        .map(|k| format!("{}*g{}={}", cost(k / 12, k % 12), k / 12, k % 12))
        .collect();
    let (p, a) = answer(&json!({
        "sets": {"who": "0..11"},
        "choices": [{"for": {"g": "who"}, "name": "g{g}", "values": "who"}],
        "constraints": [{"all_different": [{"for": {"g": "who"}, "each": "g{g}"}]}],
        "minimize": costs
    }));
    let best = &a.json(&p)["best"];
    assert_eq!(best["value"], json!(least[&0xfff]), "{}", a.text(&p));
    assert_eq!(best["proof"]["by"], json!("linear-sum"));
    // Every pair of 60 facts has one that holds: 59 are needed, and added up they show 30.
    let (p, a) = answer(&json!({
        "sets": {"f": "1..60"},
        "constraints": [{"for": {"a,b": "pairs of f"}, "any": ["f{a}", "f{b}"]}],
        "minimize": [{"for": {"a": "f"}, "each": "f{a}"}]
    }));
    let json = a.json(&p);
    assert_eq!(json["best"]["value"], json!(59), "{}", a.text(&p));
    if json["best"]["proof"]["proved"] == json!(false) {
        assert_eq!(json["best"]["no_better_than"], json!(30));
        assert!(
            a.text(&p).contains("nothing below 30 exists"),
            "{}",
            a.text(&p)
        );
    }
}

/// What a request says once read, without the names its constraints go by.
fn said(request: Value) -> String {
    let p = Problem::parse(&request).unwrap_or_else(|e| panic!("{e}: {request}"));
    let kinds: Vec<&Kind> = p.constraints.iter().map(|c| &c.kind).collect();
    let choices: Vec<_> = p.choices.iter().map(|c| (&c.name, &c.values)).collect();
    format!(
        "{:?} {choices:?} {:?} {kinds:?} {:?}",
        p.facts, p.numbers, p.objective
    )
}

#[test]
fn a_template_says_what_its_cases_say_one_by_one() {
    let maps = json!({"m": {"grid": [2, 2]}, "c": {"links": [["hall", "crypt"], ["hall", "attic"]], "places": ["well"]}});
    let sets = json!({"who": ["ann", "bob", "cid"], "floor": "1..3", "job": [["saw", 4, "ann"], ["oil", 2, "bob"]]});
    for (short, long) in [
        // Places, links, neighbours, border, one way of a grid.
        (
            json!([{"for": {"p": "m"}, "any": ["x_{p}", "!y_{p}"]}]),
            json!([{"any": ["x_0,0", "!y_0,0"]}, {"any": ["x_1,0", "!y_1,0"]},
                   {"any": ["x_0,1", "!y_0,1"]}, {"any": ["x_1,1", "!y_1,1"]}]),
        ),
        (
            json!([{"for": {"a,b": "m"}, "at_most": 1, "of": ["x_{a}", "x_{b}"]}]),
            json!([{"at_most": 1, "of": ["x_0,0", "x_1,0"]}, {"at_most": 1, "of": ["x_0,1", "x_1,1"]},
                   {"at_most": 1, "of": ["x_0,0", "x_0,1"]}, {"at_most": 1, "of": ["x_1,0", "x_1,1"]}]),
        ),
        (
            json!([{"for": {"a,b": "m down"}, "any": ["{a}", "{b}"]}, {"for": {"a,b": "m right"}, "any": ["{a}", "{b}"]}]),
            json!([{"any": ["0,0", "0,1"]}, {"any": ["1,0", "1,1"]}, {"any": ["0,0", "1,0"]}, {"any": ["0,1", "1,1"]}]),
        ),
        (
            json!([{"for": {"p": "c"}, "at_least": 1, "of": [{"for": {"q": "c near {p}"}, "each": "lit_{q}"}, "alone_{p}"]}]),
            json!([{"at_least": 1, "of": ["alone_well"]}, {"at_least": 1, "of": ["lit_crypt", "lit_attic", "alone_hall"]},
                   {"at_least": 1, "of": ["lit_hall", "alone_crypt"]}, {"at_least": 1, "of": ["lit_hall", "alone_attic"]}]),
        ),
        // Two variables, one waiting for the other; a condition; pairs; both ways.
        (
            json!([{"for": {"a": "c near {z}", "z": ["hall"]}, "all": ["{z}-{a}"]}]),
            json!([{"all": ["hall-crypt"]}, {"all": ["hall-attic"]}]),
        ),
        (
            json!([{"for": {"i": "floor", "j": "floor"}, "where": ["{i} < {j}", "{j} != 3"], "any": ["{i}{j}"]}]),
            json!([{"any": ["12"]}]),
        ),
        (
            json!([{"for": {"a,b": "pairs of who"}, "all_different": ["at_{a}", "at_{b}"]}]),
            json!([{"all_different": ["at_ann", "at_bob"]}, {"all_different": ["at_ann", "at_cid"]}, {"all_different": ["at_bob", "at_cid"]}]),
        ),
        (
            json!([{"for": {"a,b": "c both ways"}, "any": ["{a}>{b}"]}]),
            json!([{"any": ["crypt>hall"]}, {"any": ["attic>hall"]}, {"any": ["hall>crypt"]}, {"any": ["hall>attic"]}]),
        ),
        (
            json!([{"for": {"k,n": [["fire", 2], ["ice", 3]]}, "exactly": "{n}", "of": [{"for": {"w": "who"}, "each": ["{k}_{w}", "2*{k}_{w}"], "where": "{w} != bob"}]}]),
            json!([{"exactly": 2, "of": ["fire_ann", "2*fire_ann", "fire_cid", "2*fire_cid"]},
                   {"exactly": 3, "of": ["ice_ann", "2*ice_ann", "ice_cid", "2*ice_cid"]}]),
        ),
        // A table: all its columns, or the first ones.
        (
            json!([{"for": {"j,d,w": "job"}, "at_most": "{d}", "of": ["3*{j}_{w}", {"for": {"k": "job"}, "each": "{k}"}]}]),
            json!([{"at_most": 4, "of": ["3*saw_ann", "saw", "oil"]}, {"at_most": 2, "of": ["3*oil_bob", "saw", "oil"]}]),
        ),
        (
            json!([{"for": {"a,b": "pairs of job"}, "any": ["{a}", "{b}"]}, {"for": {"j,d": "job"}, "any": ["{j}{d}"]}]),
            json!([{"any": ["saw", "oil"]}, {"any": ["saw4"]}, {"any": ["oil2"]}]),
        ),
        (
            json!([{"apart": [{"for": {"w": "who"}, "each": {"x": "day_{w}", "w": 2}}]}]),
            json!([{"apart": [{"x": "day_ann", "w": 2}, {"x": "day_bob", "w": 2}, {"x": "day_cid", "w": 2}]}]),
        ),
    ] {
        let with = |constraints: Value, short: bool| {
            let who = ["ann", "bob", "cid"];
            let (choices, numbers) = if short {
                (
                    json!([{"for": {"w": "who"}, "name": "at_{w}", "values": "floor"}]),
                    json!([{"for": {"w": "who"}, "name": "day_{w}", "min": 1, "max": 9}]),
                )
            } else {
                (
                    who.map(|w| json!({"name": format!("at_{w}"), "values": ["1", "2", "3"]}))
                        .to_vec()
                        .into(),
                    who.map(|w| json!({"name": format!("day_{w}"), "min": 1, "max": 9}))
                        .to_vec()
                        .into(),
                )
            };
            json!({"maps": maps, "sets": sets, "choices": choices, "numbers": numbers, "constraints": constraints})
        };
        assert_eq!(said(with(short, true)), said(with(long, false)));
    }
}

#[test]
fn a_request_that_makes_no_sense_is_refused_with_what_to_change() {
    let with = |c: Value| {
        json!({"maps": {"m": {"grid": [3, 2]}, "c": {"links": [["a", "b"]]}}, "sets": {"s": ["u", "v"]},
               "choices": [{"name": "t", "values": ["x", "y"]}], "numbers": [{"name": "hp", "min": 0, "max": 9}],
               "constraints": [c]})
    };
    for (c, says) in [
        (
            json!({"any": ["door_{r}"]}),
            "uses {r}, which no \"for\" gives",
        ),
        (
            json!({"for": {"r": "rooms"}, "any": ["{r}"]}),
            "\"rooms\" is not something \"for\" ranges over",
        ),
        (
            json!({"for": {"a,b": "s"}, "any": ["{a}{b}"]}),
            "a row of \"s\" has 1 names, for 2 variables",
        ),
        (
            json!({"for": {"a,b": "1..3"}, "any": ["{a}{b}"]}),
            "pairs of SET",
        ),
        (
            json!({"for": {"r": "m near 9,9"}, "any": ["{r}"]}),
            "\"9,9\" is not a place of the map \"m\"",
        ),
        (
            json!({"for": {"a,b": "c right"}, "any": ["{a}{b}"]}),
            "only a grid has a right",
        ),
        (
            json!({"for": {"a": "s near {b}", "b": "s near {a}"}, "any": ["{a}"]}),
            "depend on each other",
        ),
        (
            json!({"for": {"r": "s"}, "where": "{r} < 3", "any": ["{r}"]}),
            "not both whole numbers",
        ),
        (json!({"for": {"r": "s"}, "any": ["t=z"]}), "[r=u]"),
        (json!({"any": ["mana>=3"]}), "not a declared number"),
        (json!({"any": ["hp"]}), "compare it, as in \"hp>=3\""),
        (json!({"any": ["hp>=t"]}), "to compare two numbers"),
        (
            json!({"at_most": 3, "exactly": 2, "of": ["a"]}),
            "or at_least with at_most",
        ),
        (
            json!({"at_least": -1, "of": ["a"]}),
            "a count is a whole number",
        ),
        (
            json!({"connected": "k", "places": "f_{p}"}),
            "\"k\" is not a map (declared in \"maps\": c, m)",
        ),
        (json!({"connected": "m"}), "\"floor_{p}\""),
        (
            json!({"connected": "m", "places": "f_{p}", "from": "7,7"}),
            "\"7,7\" is not a place",
        ),
        (json!({"apart": [{"x": "hp"}]}), "each block has its \"w\""),
        (
            json!({"apart": [{"x": "hp", "w": 1}, {"x": 1, "w": 1, "y": 2, "h": 1}]}),
            "either every block has a \"y\"",
        ),
        (
            json!({"apart": [{"x": "mana", "w": 1}]}),
            "name of a declared number",
        ),
        (
            json!({"of": ["t"], "allowed": [["x", "y"]]}),
            "each row has 1 values",
        ),
        (
            json!({"of": ["t"], "allowed": [["z"]]}),
            "\"z\" is not a value of \"t\"",
        ),
    ] {
        let e = Problem::parse(&with(c.clone())).expect_err(&c.to_string());
        assert!(e.contains(says), "{c}: {e}");
    }
    for (request, says) in [
        (
            json!({"numbers": [{"name": "n", "min": 3, "max": 1}]}),
            "\"min\" is at most \"max\"",
        ),
        (
            json!({"numbers": [{"name": "n", "min": 0, "max": 1_000_000}]}),
            "count in larger units",
        ),
        (
            json!({"sets": {"s": [["a", 1], ["b"]]}}),
            "whose rows have the same length",
        ),
        (
            json!({"maps": {"m": {"grid": [900, 900]}}}),
            "a grid of 1 to",
        ),
        (
            json!({"maps": {"m": {"links": [["a", "a"]]}}}),
            "linked to itself",
        ),
        (
            json!({"maps": {"m": {"grid": [2, 2]}}, "sets": {"m": ["a"]}}),
            "names two sets or maps",
        ),
        (
            json!({"maps": {"m": {"grid": [2, 2]}}, "draw": {"map": "m", "as": [["#", "wall_{p}"]]}}),
            "no constraint speaks of \"wall_0,0\"",
        ),
        (
            json!({"sets": {"s": "1..300"}, "constraints": [{"for": {"a": "s", "b": "s"}, "any": ["{a}{b}"]}]}),
            "more than 65536 cases",
        ),
    ] {
        let e = Problem::parse(&request).expect_err(&request.to_string());
        assert!(e.contains(says), "{request}: {e}");
    }
}

/// A level of a game in fewer than a thousand characters: a cave in one piece on a map of
/// three hundred places, with its key before its door and its chests in dead ends.
#[test]
fn a_whole_level_is_asked_for_in_a_few_lines() {
    let request = json!({
        "maps": {"cave": {"grid": [20, 15]}},
        "constraints": [
            {"name": "closed edge", "for": {"c": "border of cave"}, "all": ["!floor_{c}"]},
            {"name": "one piece", "connected": "cave", "places": "floor_{p}", "from": "1,1"},
            {"name": "ends", "all": ["floor_1,1", "floor_18,13"]},
            {"name": "size", "at_least": 80, "at_most": 100, "of": [{"for": {"c": "cave"}, "each": "floor_{c}"}]},
            {"name": "five chests", "exactly": 5, "of": [{"for": {"c": "cave"}, "each": "chest_{c}"}]},
            {"name": "chests stand on the floor", "for": {"c": "cave"}, "if": ["chest_{c}"], "then": ["floor_{c}"]},
            {"name": "chests are at dead ends", "for": {"c": "cave"}, "if": ["chest_{c}"], "at_most": 1,
             "of": [{"for": {"n": "cave near {c}"}, "each": "floor_{n}"}]}
        ],
        "draw": {"map": "cave", "as": [["$", "chest_{p}"], [".", "floor_{p}"]], "else": "#"},
        "show": ["nothing"], "solutions": 2, "differ": 60
    });
    assert!(request.to_string().len() < 1_000);
    let mut seen = BTreeSet::new();
    for seed in 0..4 {
        let mut request = request.clone();
        request["seed"] = json!(seed);
        let (p, a) = answer(&request);
        assert_eq!(a.solutions(), 2, "{}", a.text(&p));
        let json = a.json(&p);
        for s in json["solutions"].as_array().unwrap() {
            let drawing = s["drawing"].as_str().unwrap();
            let rows: Vec<Vec<char>> = drawing.lines().map(|l| l.chars().collect()).collect();
            assert_eq!((rows.len(), rows[0].len()), (15, 20));
            let open: BTreeSet<(usize, usize)> = (0..15)
                .flat_map(|y| (0..20).map(move |x| (x, y)))
                .filter(|&(x, y)| rows[y][x] != '#')
                .collect();
            assert!((80..=100).contains(&open.len()));
            let near = |(x, y): (usize, usize)| [(x + 1, y), (x - 1, y), (x, y + 1), (x, y - 1)];
            let (mut reached, mut todo) = (BTreeSet::new(), vec![(1, 1)]);
            while let Some(at) = todo.pop() {
                if open.contains(&at) && reached.insert(at) {
                    todo.extend(near(at));
                }
            }
            assert_eq!(reached, open, "\n{drawing}");
            let chests: Vec<_> = open.iter().filter(|c| rows[c.1][c.0] == '$').collect();
            assert_eq!(chests.len(), 5);
            for &&c in &chests {
                assert_eq!(near(c).iter().filter(|n| open.contains(n)).count(), 1);
            }
            assert!(seen.insert(drawing.to_string()));
        }
        println!("{}", json["solutions"][0]["drawing"].as_str().unwrap());
    }
}

/// A request of `examples/requests`, for a seed.
fn example(name: &str, seed: u64) -> Value {
    let path = format!(
        "{}/examples/requests/{name}.json",
        env!("CARGO_MANIFEST_DIR")
    );
    let mut request: Value = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    request["seed"] = json!(seed);
    request
}

#[test]
fn the_requests_given_as_examples_are_answered() {
    for (name, best) in [
        ("cave", None),
        ("rooms", None),
        ("tiles", None),
        ("balance", Some(380)),
        ("schedule", Some(29)),
    ] {
        let (p, a) = answer(&example(name, 1));
        assert!(a.solved(), "{name}: {}", a.text(&p));
        if let Some(best) = best {
            let json = &a.json(&p)["best"];
            assert_eq!(json["value"], json!(best), "{name}");
            assert_eq!(json["proof"]["proved"], json!(true), "{name}");
        }
    }
}

/// The level drawn is walked, from its start, by someone who knows nothing of the request:
/// without the key all but the treasure's side is reached, and with it, everything.
#[test]
fn a_level_with_a_locked_door_can_be_played() {
    let mut seen = BTreeSet::new();
    for seed in 0..6 {
        let (p, a) = answer(&example("key_and_door", seed));
        assert!(a.solved(), "{}", a.text(&p));
        let drawing = a.json(&p)["solutions"][0]["drawing"].clone();
        let rows: Vec<&[u8]> = drawing
            .as_str()
            .unwrap()
            .lines()
            .map(str::as_bytes)
            .collect();
        let walk = |walls: &[u8]| {
            let (mut reached, mut todo) = (BTreeSet::new(), vec![(1usize, 1usize)]);
            while let Some((x, y)) = todo.pop() {
                if !walls.contains(&rows[y][x]) && reached.insert((x, y)) {
                    todo.extend([(x + 1, y), (x - 1, y), (x, y + 1), (x, y - 1)]);
                }
            }
            reached
        };
        let on = |reached: &BTreeSet<(usize, usize)>, what: &[u8]| {
            reached
                .iter()
                .filter(|&&(x, y)| what.contains(&rows[y][x]))
                .count()
        };
        let (locked, open) = (walk(b"#D"), walk(b"#"));
        assert_eq!((on(&locked, b"K"), on(&locked, b"T+")), (1, 0), "{drawing}");
        assert!((60..=80).contains(&locked.len()));
        assert_eq!((on(&open, b"D"), on(&open, b"T")), (1, 1), "{drawing}");
        let all = rows.iter().flat_map(|r| r.iter()).filter(|&&c| c != b'#');
        assert_eq!(open.len(), all.count(), "{drawing}");
        assert!(seen.insert(drawing.to_string()));
    }
}

#[test]
fn rejects_extreme_integers_and_malformed_grids_before_compilation() {
    for request in [
        json!({"numbers":[{"name":"x","min":i64::MIN,"max":i64::MIN}]}),
        json!({"numbers":[{"name":"x","min":i64::MIN,"max":i64::MAX}]}),
        json!({"maximize":["-9223372036854775808*x"]}),
        json!({"constraints":[{"exactly":i64::MIN,"of":["2*x"]}]}),
        json!({"constraints":[{"apart":[{"x":i64::MIN,"w":1}]}]}),
        json!({"maps":{"m":{"grid":[2,"bad",3]}}}),
        json!({"maps":{"m":{"grid":[1,2,null]}}}),
        json!({"maps":{"m":{"grid":[4_294_967_297_u64,1]}}}),
    ] {
        assert!(Problem::parse(&request).is_err(), "{request}");
    }
    let p = Problem::parse(&json!({"constraints":[{"at_least":4_294_967_296_u64,"of":["x"]}]}))
        .unwrap();
    assert!(matches!(&p.constraints[0].kind, Kind::Count{ min, .. } if *min > 1));
}

#[test]
fn objective_range_includes_both_ends_and_the_signed_offset() {
    for key in ["maximize", "minimize"] {
        let mut request = json!({"numbers":[
            {"name":"x","min":1_000_000_000,"max":1_000_000_000},
            {"name":"one","min":1,"max":1}
        ]});
        request[key] = json!([{"for":{"i":"1..10"},"each":"1000000000*x"}]);
        assert!(
            Problem::parse(&request)
                .unwrap_err()
                .contains("objective range")
        );
        for sign in ["", "-"] {
            // Sum to exactly +/- i64::MAX, then make one endpoint a unit larger
            // in magnitude. Even i64::MIN is invalid because it cannot be negated.
            request[key] = json!([
                {"for":{"i":"1..9"},"each":format!("{sign}1000000000*x")},
                format!("{sign}223372036*x"),
                format!("{sign}854775807*one")
            ]);
            let p = Problem::parse(&request).unwrap();
            let a = Assignment {
                facts: vec![],
                picks: vec![],
                numbers: vec![1_000_000_000, 1],
            };
            let expected = if sign.is_empty() { i64::MAX } else { -i64::MAX };
            assert_eq!(p.value(&a), Some(expected));
            assert_eq!(p.objective_cost(&a).unwrap(), 0);
            assert_eq!(p.value_at(0), expected);
            request[key]
                .as_array_mut()
                .unwrap()
                .push(json!(format!("{sign}1*flag")));
            assert!(
                Problem::parse(&request)
                    .unwrap_err()
                    .contains("objective range")
            );
        }
    }
}

#[test]
fn equal_size_different_groups_require_a_fresh_certificate() {
    let p = Problem::parse(&json!({
        "choices":[{"name":"x","values":["a","b"]}],
        "constraints":[{"all":["!x=a","!x=b","p"]},{"at_most":0,"of":["2*p"]}]
    }))
    .unwrap();
    // With just the constraints, the contradiction needs the weighted sum.
    // Once the choice domain is restored, the first constraint alone rules it out.
    let mut engine = Engine::new(&p);
    assert_eq!(engine.certify(&[2, 3]).unwrap(), Some(Checker::Derived));
    let expected = engine.certify(&[0, 2]).unwrap().unwrap();
    assert_ne!(expected, Checker::Derived);
    let Settled::Proved {
        checker, groups, ..
    } = engine.settle(vec![2, 3]).unwrap()
    else {
        panic!("missing certificate");
    };
    assert_eq!(groups, vec![Role::HasValue(0), Role::Constraint(0)]);
    assert_eq!(checker, expected);
}

#[test]
fn guarded_count_charges_each_copy_before_encoding() {
    let guards: Vec<_> = (0..2000).map(|i| format!("g{i}")).collect();
    let of: Vec<_> = (0..2000).map(|i| format!("x{i}")).collect();
    // Two thousand unit clauses carrying two thousand conditions each.
    let mut r = json!({"constraints":[{"if":guards,"at_most":0,"of":of}]});
    assert!(Problem::parse(&r).unwrap_err().contains("too large"));
    // A lower bound of 1 only emits a single clause, even with many conditions.
    let c = r["constraints"][0].as_object_mut().unwrap();
    c.remove("at_most");
    c.insert("at_least".into(), json!(1));
    Problem::parse(&r).unwrap();
}

#[test]
fn a_proof_about_distant_solutions_reports_the_distance() {
    let p = Problem::parse(&json!({"choices":{"x":["a","b"]},"solutions":2,"differ":2})).unwrap();
    let v = p.solve().json(&p);
    assert_eq!(v["no_other"]["proved"], true);
    assert_eq!(v["no_other"]["differ"], 2);
}

#[test]
fn the_reachability_check_honours_the_guard_and_its_polarity() {
    for guard in [-3, 3] {
        let rule = Reach::new(vec![1, 2], vec![], vec![(0, 1)]).when(guard);
        assert!(rule.literals().any(|l| l == guard));
        assert!(rule.holds(|l| l == -guard || matches!(l, 1 | 2)));
        assert!(!rule.holds(|l| l == guard || matches!(l, 1 | 2)));
    }
}

#[test]
fn projection_never_relabels_a_proof_for_a_consistent_problem() {
    // All positions and names agree. Only one sign distinguishes the requests.
    let first = json!({"constraints":[{"name":"gate","all":["x","!x"]}]});
    let (a, proof) = answer(&first);
    let (b, model) = answer(&json!({"constraints":[{"name":"gate","all":["x","x"]}]}));
    assert!(proof.impossible());
    assert!(model.solved());
    assert_eq!(proof.json(&a)["conflicting"]["proved"], true);
    for (result, wrong) in [(&proof, &b), (&model, &a)] {
        let v = result.json(wrong);
        assert_eq!(v["status"], "unknown", "{v}");
        assert_eq!(v["error"], "problem_mismatch");
        assert_eq!(v["solutions"], json!([]));
        assert!(v.get("conflicting").is_none());
        assert!(result.text(wrong).starts_with("UNKNOWN"));
    }
    // Independently parsed requests cannot authenticate a previous answer.
    let rebuilt = Problem::parse(&first).unwrap();
    assert_eq!(proof.json(&rebuilt)["error"], "problem_mismatch");
    assert_eq!(proof.json(&a.clone()), proof.json(&a));
    assert_eq!(proof.text(&a.clone()), proof.text(&a));
}

#[test]
fn projection_checks_the_source_before_indexing_the_other_request() {
    let (p, optimum) = answer(&json!({
        "choices":[{"name":"door","values":["open","closed"]}],
        "constraints":[{"all":["door=closed"]}],
        "minimize":["door=closed"]
    }));
    assert!(optimum.solved());
    let saved = p.clone();
    drop(p);
    assert_eq!(optimum.json(&saved)["best"]["value"], 1);
    let short = Problem::parse(&json!({"choices":[{"name":"door","values":["open"]}]})).unwrap();
    assert_eq!(optimum.json(&short)["error"], "problem_mismatch");
    assert!(optimum.text(&short).starts_with("UNKNOWN"));
    let empty = Problem::parse(&json!({})).unwrap();
    assert!(optimum.json(&empty).get("best").is_none());
    assert!(optimum.text(&empty).starts_with("UNKNOWN"));
}

#[test]
fn the_listing_limit_is_not_a_completeness_certificate() {
    for size in [19, 20, 21] {
        let domain: Vec<_> = (0..size).map(|i| format!("v{i}")).collect();
        let (p, a) = answer(&json!({
            "choices":[{"name":"color","values":domain}], "solutions":20
        }));
        let listed = size.min(20);
        let total = (size < 20).then_some(size);
        assert_eq!(
            a.counts(&p),
            Some(SolutionCounts {
                listed,
                total,
                optimal: None
            })
        );
        assert_eq!(
            a.json(&p)["counts"],
            json!({"listed":listed, "total":total, "optimal":null})
        );
    }
}

#[test]
fn cost_and_distance_limit_what_an_exclusion_counts() {
    // Three feasible assignments, exactly one optimum.
    let (p, a) = answer(&json!({
        "constraints":[{"any":["a","b"]}], "solutions":5, "minimize":["a"]
    }));
    assert_eq!(a.json(&p)["no_other"]["cost_at_most"], 0);
    assert_eq!(
        a.counts(&p),
        Some(SolutionCounts {
            listed: 1,
            total: None,
            optimal: Some(1)
        })
    );

    // Here the exclusion holds at every cost.
    let (p, a) = answer(&json!({
        "constraints":[{"all":["a","b"]}], "solutions":5, "minimize":["a"]
    }));
    assert_eq!(
        a.counts(&p),
        Some(SolutionCounts {
            listed: 1,
            total: Some(1),
            optimal: Some(1)
        })
    );

    // All three slots attain the same optimum, but only one can be listed.
    let (p, a) = answer(&json!({
        "choices":[{"name":"slot","values":["x","y","z"]}],
        "constraints":[{"any":["a","!a"]}], "solutions":5, "differ":2, "minimize":["a"]
    }));
    let j = a.json(&p);
    assert_eq!(j["best"]["proof"]["proved"], true);
    assert_eq!(j["no_other"]["proved"], true);
    assert_eq!(j["no_other"]["differ"], 2);
    assert_eq!(
        j["counts"],
        json!({"listed":1, "total":null, "optimal":null})
    );
}

#[test]
fn counting_requires_distinct_original_assignments_and_the_same_source() {
    let v = json!({"constraints":[{"exactly":1,"of":["a","b","c"]}], "solutions":4, "show":["a"]});
    let (p, mut a) = answer(&v);
    assert_eq!(a.counts(&p.clone()).unwrap().total, Some(3));
    let unrelated = Problem::parse(&v).unwrap();
    assert_eq!(a.counts(&unrelated), None);
    assert!(a.json(&unrelated).get("counts").is_none());
    a.solutions[1] = a.solutions[0].clone();
    assert_eq!(a.counts(&p).unwrap().total, None);
}

#[test]
fn open_or_unchecked_evidence_cannot_certify_a_count() {
    let (p, a) =
        answer(&json!({"constraints":[{"all":["a","b"]}], "solutions":5, "maximize":["a"]}));
    let (q, mut b) = answer(&json!({"constraints":[{"all":["a","!a"]}]}));
    assert_eq!(b.counts(&q).unwrap().total, Some(0));
    assert_eq!(Answer::unknown(&q, 0).counts(&q).unwrap().total, None);
    for pending in [Settled::Open, Settled::Unchecked { groups: vec![] }] {
        let mut no_optimum = a.clone();
        no_optimum.best.as_mut().unwrap().1 = pending.clone();
        assert_eq!(no_optimum.counts(&p).unwrap().optimal, None);
        let mut a = a.clone();
        a.others = Some(pending.clone());
        assert_eq!(
            a.counts(&p),
            Some(SolutionCounts {
                listed: 1,
                total: None,
                optimal: None
            })
        );
        b.status = Status::Impossible(pending);
        assert_eq!(b.counts(&q).unwrap().total, None);
    }
}

#[test]
fn distance_schema_matches_the_parser_at_both_ends() {
    let schema = &spec().parameters["properties"]["differ"];
    assert_eq!(schema["minimum"], 1);
    assert_eq!(schema["maximum"], MAX_FACTS);
    for n in [0, 1, MAX_FACTS, MAX_FACTS + 1] {
        let v = json!({"constraints":[{"any":["a","b"]}], "differ":n});
        assert_eq!(Problem::parse(&v).is_ok(), (1..=MAX_FACTS).contains(&n));
    }
}

#[test]
fn choice_map_and_declaration_list_describe_the_same_domains() {
    let schema = &spec().parameters["properties"]["choices"];
    assert_eq!(schema["type"], json!(["array", "object"]));
    assert_eq!(
        schema["additionalProperties"],
        schema["items"]["properties"]["values"]
    );
    for domain in [json!(["1", "2", "3"]), json!("1..3")] {
        let map = json!({"choices":{"x":domain}, "solutions":4});
        let list = json!({"choices":[{"name":"x","values":domain}], "solutions":4});
        let (p, a) = answer(&map);
        let (q, b) = answer(&list);
        assert_eq!(a.counts(&p).unwrap().total, Some(3));
        assert_eq!(a.json(&p), b.json(&q));
    }
}

#[test]
fn report_limits_the_fact_summary_to_the_visible_names() {
    for size in [1, 40, 41] {
        let mut all: Vec<_> = (0..size).map(|i| format!("v{i}")).collect();
        all.extend(["hidden".into(), "!secret".into()]);
        let v = json!({"constraints":[{"all":all}], "show":["v*"], "solutions":2});
        let out = run(&v);
        let data = out.structured.unwrap();
        assert_eq!(data["counts"]["total"], 1);
        assert!(
            data["solutions"][0]["true"]
                .as_array()
                .unwrap()
                .contains(&json!("hidden"))
        );
        assert_eq!(data["solutions"][0]["false"], json!(["secret"]));
        assert!(out.text.contains("Shown false facts: none"), "{}", out.text);
        assert!(!out.text.contains("every other fact"));
        assert!(!out.text.contains("hidden") && !out.text.contains("secret"));
    }
    let mut all: Vec<_> = (0..41).map(|i| format!("!v{i}")).collect();
    all.push("hidden".into());
    let out = run(&json!({"constraints":[{"all":all}], "show":["v*"]}));
    assert!(out.text.contains("Shown false facts: 41"), "{}", out.text);
    assert!(!out.text.contains("every other fact"));
}

#[test]
fn report_distinguishes_assignments_from_filtered_views() {
    // All three assignments agree on the only visible fact.
    let mut v = json!({"constraints":[{"all":["a"]},{"any":["b","c"]}], "show":["a"]});
    for limit in [2, 3, 4] {
        v["solutions"] = json!(limit);
        let (p, a) = answer(&v);
        let out = run(&v);
        assert_eq!(out.text, a.text(&p));
        assert_eq!(out.structured, Some(a.json(&p)));
        assert!(out.text.contains("full assignments"));
        assert_eq!(
            out.text.matches("Shown true facts: a").count(),
            limit.min(3)
        );
        assert_eq!(out.text.contains("Listing limit reached"), limit <= 3);
        assert_eq!(out.text.contains("Total unknown"), limit <= 3);
        assert_eq!(out.text.contains("Exact total = 3"), limit > 3);
    }
    let out = run(&json!({"choices":{"x":["a","b"]},"show":["z"],"solutions":3}));
    assert_eq!(
        out.text
            .matches("No names match the display filter.")
            .count(),
        2
    );
    assert!(out.text.contains("Exact total = 2"));
}

#[test]
fn report_keeps_total_and_optimal_counts_separate() {
    let v = json!({"constraints":[{"any":["a","b"]}],"minimize":["a"],"solutions":5});
    let (p, mut a) = answer(&v);
    let text = a.text(&p);
    assert!(
        text.contains("Total unknown") && text.contains("Exact optimal count = 1"),
        "{text}"
    );
    a.others = Some(Settled::Unchecked { groups: vec![] });
    let text = a.text(&p);
    assert!(text.contains("Total unknown") && text.contains("Optimal count unknown"));
    let out = run(&json!({"choices":{"x":["a","b"]},"solutions":2,"differ":2}));
    assert!(
        out.text.contains("Total unknown") && out.text.contains("Closer assignments may exist.")
    );
}

#[test]
fn report_warns_before_identical_drawings() {
    let out = run(&json!({
        "maps":{"m":{"grid":[1,1]}},
        "choices":{"color":["red","blue"]},
        "constraints":[{"all":["v_0,0"]}],
        "draw":{"map":"m","as":[["#","v_{p}"]],"else":"."},
        "show":["none"],"solutions":3
    }));
    assert_eq!(
        out.text.lines().filter(|l| *l == "#").count(),
        2,
        "{}",
        out.text
    );
    assert!(out.text.contains("Exact total = 2"));
    assert!(out.text.find("full assignments").unwrap() < out.text.find("#1").unwrap());
}

#[test]
fn provenance_tracks_duplicate_labels_across_reorderings() {
    for (second, third, last) in [("y", "!x", 3), ("!x", "y", 2)] {
        let v = json!({"constraints":[
            {"name":"gate","all":["x"]},
            {"name":"gate","all":[second]},
            {"name":"gate","all":[third]}
        ]});
        let (p, a) = answer(&v);
        let proof = &a.json(&p)["conflicting"];
        assert_eq!(proof["proved"], true);
        assert_eq!(proof["constraints"], json!(["\"gate\"", "\"gate\""]));
        assert_eq!(
            proof["constraint_refs"],
            json!([
                {"input":1,"expanded":1},{"input":last,"expanded":last}
            ])
        );
        let text = a.text(&p);
        assert!(
            text.contains("- #1 \"gate\"") && text.contains(&format!("- #{last} \"gate\"")),
            "{text}"
        );
    }
}

#[test]
fn provenance_separates_a_plain_rule_from_a_template_and_retains_case_positions() {
    let v = json!({"constraints":[
        {"name":"same","all":["x"]},
        {"name":"same","for":{"i":["one","two"]},"all":["a{i}"]},
        {"name":"same","for":{"i":["one"]},"all":["!x"]}
    ]});
    let (p, a) = answer(&v);
    assert_eq!(
        a.json(&p)["conflicting"]["constraint_refs"],
        json!([
            {"input":1,"expanded":1},{"input":3,"expanded":4}
        ])
    );
    let text = a.text(&p);
    assert!(text.contains("- #1 \"same\"\n- #3 \"same\" for "), "{text}");
    assert!(!text.contains("for ,"));
    let unchecked = Settled::Unchecked {
        groups: vec![Role::Constraint(1), Role::Constraint(2)],
    };
    let j = Answer::settled_json(&p, &unchecked);
    assert_eq!(j["proved"], false);
    assert_eq!(
        j["constraint_refs"],
        json!([{"input":2,"expanded":2},{"input":2,"expanded":3}])
    );
}

#[test]
fn provenance_covers_the_best_proof_and_listing_exclusion() {
    let v = json!({"constraints":[{"name":"gate","all":["x"]},{"name":"gate","all":["y"]}],
                 "minimize":["x"],"solutions":3});
    let (p, a) = answer(&v);
    let j = a.json(&p);
    assert_eq!(
        j["best"]["proof"]["constraint_refs"],
        json!([{"input":1,"expanded":1}])
    );
    assert_eq!(
        j["no_other"]["constraint_refs"],
        json!([
            {"input":1,"expanded":1},{"input":2,"expanded":2}
        ])
    );
    assert!(a.json(&Problem::parse(&v).unwrap()).get("best").is_none());
    let (plain, b) = answer(&json!({"constraints":[{"all":["x","!x"]}]}));
    assert!(
        b.json(&plain)["conflicting"]
            .get("constraint_refs")
            .is_none()
    );
}

#[test]
fn provenance_quotes_ambiguous_names_and_distinguishes_numeric_labels() {
    let text = |v: &Value| run(v).text;
    let both = text(&json!({"constraints":[{"any":["none","!none"]}],"solutions":3}));
    assert!(
        both.contains("true: \"none\"\nfalse: none")
            && both.contains("true: none\nfalse: \"none\""),
        "{both}"
    );
    assert_ne!(
        text(&json!({"constraints":[{"all":["a, b"]}]})),
        text(&json!({"constraints":[{"all":["a","b"]}]}))
    );
    for digit in ["0", "-1", "12"] {
        let integer = digit.parse::<i64>().unwrap();
        let choice = text(&json!({"choices":{"x":[digit]}}));
        let number = text(&json!({"numbers":[{"name":"x","min":integer,"max":integer}]}));
        assert!(choice.contains(&format!("x = \"{digit}\"")), "{choice}");
        assert!(number.contains(&format!("x = {integer}")), "{number}");
    }
    let odd = "a\"b\\c; d";
    let quoted = serde_json::to_string(odd).unwrap();
    let t = text(&json!({"choices":[{"name":odd,"values":[odd]}]}));
    assert!(t.contains(&format!("{quoted} = {quoted}")), "{t}");
    let rule = text(&json!({"constraints":[{"name":"a\nb","all":["x","!x"]}]}));
    assert!(rule.contains(r#""a\nb""#), "{rule}");
}

#[test]
fn provenance_obeys_the_expanded_limit_for_a_map_rule_too() {
    let v = json!({"constraints":[{"all":["x"]}]});
    let mut p = Problem::parse(&v).unwrap();
    p.constraints
        .resize(MAX_CONSTRAINTS, p.constraints[0].clone());
    let maps = json!({"m":{"grid":[1,1]}});
    let names = Names::read(None, Some(&maps)).unwrap();
    for rule in [
        json!({"connected":"m","places":"v_{p}"}),
        json!({"all":["x"]}),
    ] {
        assert!(
            p.read_constraint(&names, 1, &rule)
                .unwrap_err()
                .contains(&MAX_CONSTRAINTS.to_string())
        );
        assert_eq!(p.constraints.len(), MAX_CONSTRAINTS);
    }
}

fn outposts() -> Value {
    json!({
        "maps":{"coast":{"links":[["a","b"],["b","c"],["c","d"],["d","e"],["e","f"]]}},
        "numbers":[{"for":{"p":"coast"},"name":"crew_{p}","min":0,"max":3}],
        "constraints":[
            {"exactly":2,"of":[{"for":{"p":"coast"},"each":"crew_{p}"}]},
            {"exactly":2,"of":[{"for":{"p":"coast"},"each":"beacon_{p}"}]},
            {"for":{"p":"coast"},"if":["beacon_{p}"],"then_any":["crew_{p}>=2","bell_{p}"]},
            {"for":{"p,q":"coast"},"at_most":1,"of":["beacon_{p}","beacon_{q}"]},
            {"at_least":1,"of":["crew_b"]},
            {"all":["!beacon_a","crew_a=0","crew_b<=1"]}
        ]
    })
}

#[test]
fn populated_areas_respect_late_bounds_exclusions_and_seed() {
    let mut request = outposts();
    let mut seen = BTreeSet::new();
    for seed in 0..12 {
        request["seed"] = json!(seed);
        let p = Problem::parse(&request).unwrap();
        let layout = p.populate_map().unwrap();
        let result = p.solve();
        assert_eq!(result, p.solve());
        assert_eq!(result.solutions, vec![layout]);
        let out = result.json(&p);
        assert_eq!(
            out["counts"],
            json!({"listed":1,"total":null,"optimal":null})
        );
        let s = &out["solutions"][0];
        let flags = s["true"].as_array().unwrap();
        let mut previous = false;
        let mut beacons = 0;
        let mut crew = 0;
        for q in 'a'..='f' {
            let n = s["numbers"][format!("crew_{q}")].as_i64().unwrap();
            let placed = flags.contains(&json!(format!("beacon_{q}")));
            if placed {
                assert!(q != 'a' && !previous);
                assert!(n >= 2 || flags.contains(&json!(format!("bell_{q}"))));
                beacons += 1;
            }
            previous = placed;
            crew += n;
        }
        assert_eq!((crew, beacons), (2, 2));
        assert_eq!(s["numbers"]["crew_a"], 0);
        assert_eq!(s["numbers"]["crew_b"], 1);
        seen.insert(s.to_string());
    }
    assert!(seen.len() > 1);
}

#[test]
fn a_missed_placement_never_means_impossible() {
    let mut request = outposts();
    // Two overlapping quotas can use the same beacon. The placement pass
    // will try two extra sites or fail, and the original rules must win.
    request["constraints"].as_array_mut().unwrap().extend([
        json!({"exactly":1,"of":["beacon_b"]}),
        json!({"exactly":1,"of":["beacon_d"]}),
    ]);
    let (p, result) = answer(&request);
    assert!(p.populate_map().is_none());
    assert!(result.solved());
    assert!(p.satisfied(&result.solutions[0]));
    request["constraints"]
        .as_array_mut()
        .unwrap()
        .push(json!({"at_least":4,"of":["crew_b"]}));
    let (p, result) = answer(&request);
    assert!(p.populate_map().is_none());
    assert!(result.impossible());
}

#[test]
fn map_population_leaves_enumeration_optimisation_and_plain_requests_alone() {
    for extra in [json!({"solutions":2}), json!({"minimize":["crew_f"]})] {
        let mut request = outposts();
        request
            .as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        let (p, result) = answer(&request);
        assert!(p.populate_map().is_none());
        assert_eq!(result.solutions(), p.solutions);
        if p.objective.is_some() {
            assert_eq!(result.json(&p)["solutions"][0]["numbers"]["crew_f"], 0);
        }
    }
    let p = Problem::parse(&json!({
        "numbers":[{"name":"a","min":0,"max":1},{"name":"b","min":0,"max":1}],
        "constraints":[{"exactly":1,"of":["a","b"]},{"exactly":1,"of":["x","y"]}]
    }))
    .unwrap();
    assert!(p.populate_map().is_none());
}

#[test]
fn direct_rows_match_the_original_rules_on_every_small_layout() {
    let mut request = json!({
        "maps":{"bay":{"places":["a","b"]}},
        "numbers":[{"for":{"p":"bay"},"name":"g_{p}","min":0,"max":3}],
        "constraints":[
            {"at_least":1,"of":["g_a"]}, {"at_most":2,"of":["g_a"]},
            {"at_most":1,"of":["x","y"]}, {"at_most":1,"of":["z","z"]},
            {"if":["x"],"then_any":["g_a>=2","bell"]},
            {"if":["y"],"then_any":["!bell"]},
            {"all":["!unused","g_b<=2"]}, {"all":[]},
            {"exactly":1,"of":["x","y"]}
        ]
    });
    let ordinary = Problem::parse(&request).unwrap();
    // Pad the map without changing the rules, names or variable order.
    request["numbers"] = json!([{"name":"g_a","min":0,"max":3},{"name":"g_b","min":0,"max":3}]);
    request["maps"]["bay"]["places"] = json!((0..=expand::MAX_PLACES).collect::<Vec<_>>());
    let direct = Problem::parse(&request).unwrap();
    assert_eq!(direct.facts, ordinary.facts);
    assert_eq!(direct.numbers[0].name, "g_a");
    assert_eq!(direct.numbers[1].name, "g_b");
    assert_eq!(direct.local.len(), 8);
    assert_eq!(direct.constraints.len(), 1);
    let mut valid = 0;
    for mask in 0..32 {
        for a in 0..=3 {
            for b in 0..=3 {
                let assignment = Assignment {
                    facts: (0..5).map(|i| mask & (1 << i) != 0).collect(),
                    numbers: vec![a, b],
                    picks: vec![],
                };
                assert_eq!(
                    direct.satisfied(&assignment),
                    ordinary.satisfied(&assignment)
                );
                valid += usize::from(direct.satisfied(&assignment));
            }
        }
    }
    assert_eq!(valid, 15);
}

#[test]
fn direct_layout_keeps_the_order_of_protection_alternatives() {
    let mut request = json!({
        "maps":{"bay":{"places":(0..=expand::MAX_PLACES).collect::<Vec<_>>()}},
        "numbers":[{"name":"a","min":0,"max":1},{"name":"b","min":0,"max":1}],
        "constraints":[
            {"exactly":1,"of":["a","b"]}, {"exactly":1,"of":["x"]},
            {"if":["x"],"then_any":["lamp","bell"]},
            {"if":["x"],"then_any":["bell","lamp"]},
            {"if":["lamp"],"then_any":["guard"]}
        ]
    });
    let (p, result) = answer(&request);
    assert_eq!(
        result.json(&p)["solutions"][0]["true"],
        json!(["x", "lamp", "guard"])
    );
    assert_eq!(result.json(&p.clone()), result.json(&p));
    request["constraints"][2]["then_any"] = json!([]);
    let (p, result) = answer(&request);
    assert_eq!(result.json(&p)["status"], "unknown");
}

#[test]
fn map_template_headers_preserve_late_diagnostics_and_dynamic_labels() {
    let mut request = json!({
        "maps":{"bay":{"links":[["a","b"]]}},
        "sets":{"rooms":[["a","1"],["b","bad"]]},
        "constraints":[{"name":"crew", "for":{"p,n":"rooms"},"at_most":"{n}","of":["guard_{p}"]}]
    });
    let bad = |q: &Value| Problem::parse(q).unwrap_err();
    let message = bad(&request);
    assert!(
        message.contains("crew") && message.ends_with("[n=bad p=b]"),
        "{message}"
    );
    request["constraints"][0]["name"] = json!("crew {p}");
    assert!(bad(&request).contains("crew b"));
    request["constraints"][0]["name"] = json!("");
    request["sets"]["rooms"] = json!([]);
    assert!(Problem::parse(&request).unwrap().constraints.is_empty());
    request["constraints"][0] = json!({"for":{"p":"bay"},"all":["a"],"at_most":1,"of":["b"]});
    assert!(bad(&request).contains("found: all, at_most"));
}

#[test]
fn map_template_headers_leave_each_row_its_own_condition_and_quota() {
    let p = Problem::parse(&json!({
        "maps":{"bay":{"links":[["a","b"]]}},
        "sets":{"job":[["a",0],["b",1]]},
        "constraints":[
            {"name":"quota","for":{"p,n":"job"},"if":["open_{p}"],
             "at_least":"{n}","at_most":"{n}","of":["guard_{p}"]},
            {"for":{"p":"bay"},"all":["open_{p}"]}
        ]
    }))
    .unwrap();
    assert_eq!(p.constraints.len(), 4);
    let result = p.solve().json(&p);
    let s = &result["solutions"][0];
    assert!(s["false"].as_array().unwrap().contains(&json!("guard_a")));
    assert!(s["true"].as_array().unwrap().contains(&json!("guard_b")));
}
