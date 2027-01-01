use super::focus::Certainty;
use super::*;
use serde_json::json;
use std::collections::BTreeSet;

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

fn answer_within(request: &Value, limits: Limits) -> (Theory, Answer) {
    let (theory, query) = Theory::parse(request).unwrap_or_else(|e| panic!("{e}: {request}"));
    let answer = theory.resolve(&query, limits);
    (theory, answer)
}

fn answer(request: Value) -> (Theory, Answer) {
    answer_within(&request, Limits::DEFAULT)
}

fn text(request: Value) -> String {
    let (theory, answer) = answer(request);
    answer.text(&theory)
}

fn refused(request: Value) -> String {
    match Theory::parse(&request) {
        Err(e) => e,
        Ok(_) => panic!("accepted: {request}"),
    }
}

// ---- the meaning of a request, read again from its JSON by code that shares nothing with
// the module: every way of giving each claim and each value of each choice a truth value,
// and for each statement and rule the set of those it accepts ----

/// A set of assignments, one bit each.
type Set = Vec<u64>;

struct Reader {
    atoms: Vec<String>,
    /// What each statement and rule accepts, in the order below.
    accepts: Vec<Set>,
    /// How the answer names each of them: kind, then literal, rule number or choice.
    keys: Vec<(String, String)>,
    trust: Vec<Option<u64>>,
    all: Set,
}

fn strings(v: &Value) -> Vec<String> {
    v.as_array()
        .map(|a| a.iter().map(|x| x.as_str().unwrap().to_string()).collect())
        .unwrap_or_default()
}

impl Reader {
    fn new(request: &Value) -> Reader {
        let mut atoms = BTreeSet::new();
        let choices: Vec<(String, Vec<String>)> = request["choices"]
            .as_array()
            .map(|list| {
                list.iter()
                    .map(|c| {
                        (
                            c["name"].as_str().unwrap().to_string(),
                            strings(&c["values"]),
                        )
                    })
                    .collect()
            })
            .unwrap_or_default();
        for (name, values) in &choices {
            for v in values {
                atoms.insert(format!("{name}={v}"));
            }
        }
        let mut mention = |lit: &str| {
            atoms.insert(lit.trim_start_matches('!').to_string());
        };
        for key in ["known", "what_if", "why"] {
            strings(&request[key]).iter().for_each(|l| mention(l));
        }
        for a in request["assumed"].as_array().into_iter().flatten() {
            mention(a.as_str().or(a["claim"].as_str()).unwrap());
        }
        for rule in request["rules"].as_array().into_iter().flatten() {
            for key in ["if", "then", "then_any", "never", "any", "of"] {
                strings(&rule[key]).iter().for_each(|l| mention(l));
            }
        }
        let atoms: Vec<String> = atoms.into_iter().collect();
        assert!(atoms.len() <= 16, "too many atoms to enumerate");
        let words = (1usize << atoms.len()).div_ceil(64);
        let mut all = vec![u64::MAX; words];
        if atoms.len() < 6 {
            all[0] = (1u64 << (1 << atoms.len())) - 1;
        }
        let mut reader = Reader {
            atoms,
            accepts: vec![],
            keys: vec![],
            trust: vec![],
            all,
        };
        for (name, values) in &choices {
            let lits: Vec<String> = values.iter().map(|v| format!("{name}={v}")).collect();
            let set = reader.where_(|on| lits.iter().filter(|l| on(l)).count() == 1);
            reader.add("choice", name, None, set);
        }
        for lit in strings(&request["known"]) {
            let set = reader.literal(&lit);
            reader.add("known", &lit, None, set);
        }
        for a in request["assumed"].as_array().into_iter().flatten() {
            let lit = a.as_str().or(a["claim"].as_str()).unwrap().to_string();
            let trust = a.get("trust").and_then(Value::as_u64).unwrap_or(1);
            let set = reader.literal(&lit);
            reader.add("assumed", &lit, Some(trust), set);
        }
        for (i, rule) in request["rules"]
            .as_array()
            .into_iter()
            .flatten()
            .enumerate()
        {
            let set = reader.rule(rule);
            let trust = rule.get("trust").and_then(Value::as_u64);
            reader.add("rule", &(i + 1).to_string(), trust, set);
        }
        for lit in strings(&request["what_if"]) {
            let set = reader.literal(&lit);
            reader.add("supposed", &lit, None, set);
        }
        reader
    }

    fn add(&mut self, kind: &str, key: &str, trust: Option<u64>, set: Set) {
        self.keys.push((kind.to_string(), key.to_string()));
        self.trust.push(trust);
        self.accepts.push(set);
    }

    /// The assignments a condition on literals holds in.
    fn where_(&self, holds: impl Fn(&dyn Fn(&str) -> bool) -> bool) -> Set {
        let mut set = vec![0u64; self.all.len()];
        for bits in 0..1usize << self.atoms.len() {
            let on = |lit: &str| {
                let (negated, body) = match lit.strip_prefix('!') {
                    Some(rest) => (true, rest),
                    None => (false, lit),
                };
                let at = self.atoms.iter().position(|a| a == body).unwrap();
                (bits >> at & 1 == 1) != negated
            };
            if holds(&on) {
                set[bits / 64] |= 1 << (bits % 64);
            }
        }
        set
    }

    fn literal(&self, lit: &str) -> Set {
        self.where_(|on| on(lit))
    }

    fn rule(&self, rule: &Value) -> Set {
        let of = |key: &str| strings(&rule[key]);
        let number = |key: &str| rule.get(key).and_then(Value::as_u64).map(|n| n as usize);
        self.where_(|on| {
            let count = |key: &str| of(key).iter().filter(|l| on(l)).count();
            if rule.get("if").is_some() {
                let fires = count("if") == of("if").len();
                let then = match rule.get("then") {
                    Some(_) => count("then") == of("then").len(),
                    None => count("then_any") > 0,
                };
                !fires || then
            } else if rule.get("never").is_some() {
                count("never") < of("never").len()
            } else if rule.get("any").is_some() {
                count("any") > 0
            } else {
                let n = count("of");
                let (least, most) = match number("exactly") {
                    Some(k) => (k, k),
                    None => (
                        number("at_least").unwrap_or(0),
                        number("at_most").unwrap_or(usize::MAX),
                    ),
                };
                least <= n && n <= most
            }
        })
    }

    fn firm(&self) -> Vec<usize> {
        (0..self.keys.len())
            .filter(|&i| self.trust[i].is_none())
            .collect()
    }

    fn soft(&self) -> Vec<usize> {
        (0..self.keys.len())
            .filter(|&i| self.trust[i].is_some())
            .collect()
    }

    fn everything(&self) -> Vec<usize> {
        (0..self.keys.len()).collect()
    }

    /// The assignments every one of `items` accepts.
    fn meet(&self, items: &[usize]) -> Set {
        let mut set = self.all.clone();
        for &i in items {
            for (word, accepted) in set.iter_mut().zip(&self.accepts[i]) {
                *word &= accepted;
            }
        }
        set
    }

    fn possible(&self, items: &[usize]) -> bool {
        self.meet(items).iter().any(|w| *w != 0)
    }

    /// `items` leave no assignment in which `lit` is false.
    fn forces(&self, items: &[usize], lit: &str) -> bool {
        let lit = self.literal(lit);
        self.meet(items).iter().zip(&lit).all(|(m, l)| m & !l == 0)
    }

    /// The reader's item an item of the answer stands for: the first one stated the same
    /// way that is not in `taken`. The same statement made twice is two items.
    fn item(&self, described: &Value, taken: &[usize]) -> usize {
        let kind = described["kind"].as_str().unwrap();
        let key = match kind {
            "rule" => described["rule"].as_u64().unwrap().to_string(),
            "choice" => described["choice"].as_str().unwrap().to_string(),
            _ => described["literal"].as_str().unwrap().to_string(),
        };
        let trust = described["trust"].as_u64();
        (0..self.keys.len())
            .find(|&i| {
                self.keys[i].0 == kind
                    && self.keys[i].1 == key
                    && self.trust[i] == trust
                    && !taken.contains(&i)
            })
            .unwrap_or_else(|| panic!("no such item: {described}"))
    }

    fn items(&self, described: &Value) -> Vec<usize> {
        let mut items: Vec<usize> = vec![];
        for d in described.as_array().unwrap() {
            let i = self.item(d, &items);
            items.push(i);
        }
        items.sort_unstable();
        items
    }

    /// Every literal `items` force, as the answer lists them: once a choice's value is
    /// forced, the values it does not take go without saying.
    fn forced(&self, items: &[usize]) -> BTreeSet<String> {
        let mut out = BTreeSet::new();
        for atom in &self.atoms {
            for lit in [atom.clone(), format!("!{atom}")] {
                if self.forces(items, &lit) {
                    out.insert(lit);
                }
            }
        }
        let settled: Vec<String> = out
            .iter()
            .filter(|l| !l.starts_with('!') && l.contains('='))
            .map(|l| format!("!{}=", l.split_once('=').unwrap().0))
            .collect();
        out.retain(|l| !settled.iter().any(|choice| l.starts_with(choice)));
        out
    }

    /// The sets of assumptions which, given up, leave the rest possible, none holding
    /// another, with what each costs; cheapest first.
    fn repairs(&self) -> Vec<(u64, Vec<usize>)> {
        let (firm, soft) = (self.firm(), self.soft());
        let mut restoring: Vec<Vec<usize>> = vec![];
        for mask in 0..1u32 << soft.len() {
            let dropped: Vec<usize> = (0..soft.len())
                .filter(|i| mask >> i & 1 == 1)
                .map(|i| soft[i])
                .collect();
            let kept: Vec<usize> = firm
                .iter()
                .copied()
                .chain(soft.iter().copied().filter(|g| !dropped.contains(g)))
                .collect();
            if self.possible(&kept) {
                restoring.push(dropped);
            }
        }
        let mut least: Vec<(u64, Vec<usize>)> = restoring
            .iter()
            .filter(|r| {
                !restoring
                    .iter()
                    .any(|other| other.len() < r.len() && other.iter().all(|g| r.contains(g)))
            })
            .map(|r| (r.iter().map(|&g| self.trust[g].unwrap()).sum(), r.clone()))
            .collect();
        least.sort();
        least
    }
}

fn names(v: &Value) -> BTreeSet<String> {
    strings(v).into_iter().collect()
}

thread_local! {
    /// Reasons that rest on a supposition, seen by [`confront`]: counted so that the test
    /// which relies on that check knows it ran.
    static ON_SUPPOSED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

fn rested_on_supposed() {
    ON_SUPPOSED.with(|n| n.set(n.get() + 1));
}

/// Everything the answer claims is true of the request as the reader understands it. With
/// `whole`, the answer is also complete: the limits were wide enough to settle everything.
fn confront(request: &Value, limits: Limits, whole: bool) -> Value {
    let reader = Reader::new(request);
    let (theory, answer) = answer_within(request, limits);
    let v = answer.json(&theory);
    let context = || format!("{request}\n{}\n{v}", answer.text(&theory));
    let (firm, everything) = (reader.firm(), reader.everything());
    let known_holds = reader.possible(&firm);
    let all_hold = reader.possible(&everything);
    let status = v["status"].as_str().unwrap();
    match status {
        "consistent" => assert!(all_hold, "{}", context()),
        "conflict" => assert!(known_holds && !all_hold, "{}", context()),
        "contradiction" => assert!(!known_holds, "{}", context()),
        _ => assert!(!whole, "{}", context()),
    }
    if v["known_holds"] == true {
        assert!(known_holds, "{}", context());
    }
    if whole {
        let truth = match (known_holds, all_hold) {
            (false, _) => "contradiction",
            (true, false) => "conflict",
            (true, true) => "consistent",
        };
        assert_eq!(status, truth, "{}", context());
    }
    if let Some(conflict) = v.get("conflict") {
        let set = reader.items(&conflict["items"]);
        if whole {
            assert_eq!(conflict["proved"], true, "{}", context());
            assert_eq!(conflict["smallest"], true, "{}", context());
        }
        if conflict["proved"] == true {
            assert!(!reader.possible(&set), "{}", context());
        }
        if conflict["smallest"] == true {
            for &g in &set {
                let rest: Vec<usize> = set.iter().copied().filter(|&h| h != g).collect();
                assert!(reader.possible(&rest), "{}", context());
            }
        }
        if status == "contradiction" {
            assert!(
                set.iter().all(|&g| reader.trust[g].is_none()),
                "{}",
                context()
            );
        }
    }
    if status == "conflict" {
        let truth = reader.repairs();
        let wanted = request["repairs"].as_u64().unwrap_or(1) as usize;
        let listed: Vec<(u64, Vec<usize>)> = v["repairs"]
            .as_array()
            .unwrap()
            .iter()
            .map(|r| (r["cost"].as_u64().unwrap(), reader.items(&r["give_up"])))
            .collect();
        for (cost, give_up) in &listed {
            let kept: Vec<usize> = everything
                .iter()
                .copied()
                .filter(|g| !give_up.contains(g))
                .collect();
            assert!(reader.possible(&kept), "{}", context());
            let weighed: u64 = give_up.iter().map(|&g| reader.trust[g].unwrap()).sum();
            assert_eq!(*cost, weighed, "{}", context());
        }
        if v["cheapest_proved"] == true {
            assert_eq!(listed[0].0, truth[0].0, "{}", context());
        }
        if v["no_other_repair"] == true {
            assert_eq!(listed.len(), truth.len(), "{}", context());
        }
        if whole {
            assert_eq!(v["cheapest_proved"], true, "{}", context());
            assert_eq!(listed.len(), wanted.min(truth.len()), "{}", context());
            // Cheapest first, each one a repair that holds no other, and none missed.
            let costs: Vec<u64> = listed.iter().map(|(cost, _)| *cost).collect();
            let least: Vec<u64> = truth.iter().take(listed.len()).map(|(c, _)| *c).collect();
            assert_eq!(costs, least, "{}", context());
            for (_, give_up) in &listed {
                assert!(truth.iter().any(|(_, r)| r == give_up), "{}", context());
            }
            let distinct: BTreeSet<&Vec<usize>> = listed.iter().map(|(_, r)| r).collect();
            assert_eq!(distinct.len(), listed.len(), "{}", context());
            assert_eq!(
                v["no_other_repair"] == true,
                listed.len() < wanted,
                "{}",
                context()
            );
        }
    }
    // What is left once the first repair listed is made.
    let repaired: Option<Vec<usize>> = v["repairs"].get(0).map(|first| {
        let gone = reader.items(&first["give_up"]);
        everything
            .iter()
            .copied()
            .filter(|g| !gone.contains(g))
            .collect()
    });
    let certain = reader.forced(&firm);
    let expected = reader.forced(&everything);
    if v.get("certain").is_some() {
        let said = names(&v["certain"]);
        assert!(said.is_subset(&certain), "{}", context());
        if let Some(more) = v.get("after_repair") {
            let more = names(more);
            let after = reader.forced(repaired.as_ref().expect("a repair is listed"));
            assert!(more.is_subset(&after), "{}", context());
            assert!(more.is_disjoint(&said), "{}", context());
            if whole {
                let news: BTreeSet<String> = after
                    .into_iter()
                    .filter(|l| !certain.contains(l) && !said.contains(l))
                    .collect();
                assert_eq!(more, news, "{}", context());
            }
        } else {
            assert!(!(whole && status == "conflict"), "{}", context());
        }
        if let Some(more) = v.get("expected") {
            let more = names(more);
            assert!(all_hold && more.is_subset(&expected), "{}", context());
            assert!(more.is_disjoint(&said), "{}", context());
            if whole {
                let news: BTreeSet<String> = expected.difference(&certain).cloned().collect();
                // A value forced only now leaves out the values it rules out, said or not.
                let news: BTreeSet<String> =
                    news.into_iter().filter(|l| !said.contains(l)).collect();
                assert_eq!(more, news, "{}", context());
            }
        }
        if whole {
            assert_eq!(said, certain, "{}", context());
            assert_eq!(v["unexamined"], 0, "{}", context());
            assert_eq!(v["unchecked"], json!([]), "{}", context());
        }
    }
    let asked = strings(&request["why"]);
    let reasons = v["why"].as_array().cloned().unwrap_or_default();
    if whole && status != "contradiction" {
        assert_eq!(reasons.len(), asked.len(), "{}", context());
    }
    assert!(reasons.len() <= asked.len(), "{}", context());
    for reason in &reasons {
        let lit = reason["literal"].as_str().unwrap();
        let opposite = match lit.strip_prefix('!') {
            Some(rest) => rest.to_string(),
            None => format!("!{lit}"),
        };
        let levels: Vec<(&str, &Vec<usize>)> = match (status, &repaired) {
            ("consistent", _) => vec![("certain", &firm), ("expected", &everything)],
            ("conflict", Some(rest)) => vec![("certain", &firm), ("after_repair", rest)],
            _ => vec![("certain", &firm)],
        };
        let truth = levels
            .iter()
            .find_map(|(level, items)| {
                if reader.forces(items, lit) {
                    Some(("follows", *level))
                } else if reader.forces(items, &opposite) {
                    Some(("ruled_out", *level))
                } else {
                    None
                }
            })
            .unwrap_or(("open", ""));
        let verdict = reason["verdict"].as_str().unwrap();
        if whole {
            assert_eq!(verdict, truth.0, "{lit}\n{}", context());
        }
        match verdict {
            "follows" | "ruled_out" => {
                let target = if verdict == "follows" { lit } else { &opposite };
                let level = reason["level"].as_str().unwrap();
                let items = levels.iter().find(|(l, _)| *l == level).unwrap().1;
                assert!(reader.forces(items, target), "{lit}\n{}", context());
                assert_eq!(reason["proved"], true, "{lit}\n{}", context());
                if whole {
                    assert_eq!(level, truth.1, "{lit}\n{}", context());
                    assert_eq!(reason["smallest"], true, "{lit}\n{}", context());
                }
                let from = reader.items(&reason["from"]);
                assert!(
                    from.iter().all(|g| items.contains(g)),
                    "{lit}\n{}",
                    context()
                );
                assert!(reader.forces(&from, target), "{lit}\n{}", context());
                // "Certain" is said of what holds without anything supposed, whichever
                // refutation the search met first: one that rests on a supposition is
                // given only when there is no other.
                let supposed = |g: &usize| reader.keys[*g].0 == "supposed";
                if whole && level == "certain" && from.iter().any(supposed) {
                    let unsupposed: Vec<usize> =
                        items.iter().copied().filter(|g| !supposed(g)).collect();
                    assert!(!reader.forces(&unsupposed, target), "{lit}\n{}", context());
                    rested_on_supposed();
                }
                if reason["smallest"] == true {
                    for &g in &from {
                        let rest: Vec<usize> = from.iter().copied().filter(|&h| h != g).collect();
                        assert!(!reader.forces(&rest, target), "{lit}\n{}", context());
                    }
                }
                for ground in reason["from"].as_array().unwrap() {
                    let g = reader.item(ground, &[]);
                    let without: Vec<usize> = items.iter().copied().filter(|&h| h != g).collect();
                    let needed = !reader.forces(&without, target);
                    match ground["needed"].as_bool() {
                        Some(said) => assert_eq!(said, needed, "{lit}\n{}", context()),
                        None => assert!(!whole, "{lit}\n{}", context()),
                    }
                }
            }
            "open" => {
                let top = levels.last().unwrap().1;
                assert!(!reader.forces(top, lit), "{lit}\n{}", context());
                assert!(!reader.forces(top, &opposite), "{lit}\n{}", context());
            }
            _ => assert!(!whole, "{lit}\n{}", context()),
        }
    }
    v
}

/// A request of any shape over a few claims and choices.
fn random_request(rng: &mut Rng) -> Value {
    let claims = 1 + rng.below(6) as usize;
    let choices: Vec<(String, Vec<String>)> = (0..rng.below(3))
        .map(|c| {
            let values = (0..2 + rng.below(2)).map(|v| format!("v{v}")).collect();
            (format!("k{c}"), values)
        })
        .collect();
    let lit = |rng: &mut Rng| {
        let body = if !choices.is_empty() && rng.below(4) == 0 {
            let (name, values) = &choices[rng.below(choices.len() as u64) as usize];
            format!("{name}={}", values[rng.below(values.len() as u64) as usize])
        } else {
            format!("c{}", rng.below(claims as u64))
        };
        if rng.below(3) == 0 {
            format!("!{body}")
        } else {
            body
        }
    };
    let lits = |rng: &mut Rng, least: u64, most: u64| -> Vec<String> {
        (0..least + rng.below(most - least + 1))
            .map(|_| lit(rng))
            .collect()
    };
    let known = lits(rng, 0, 2);
    let assumed: Vec<Value> = (0..rng.below(5))
        .map(|_| {
            if rng.flip() {
                json!(lit(rng))
            } else {
                json!({"claim": lit(rng), "trust": 1 + rng.below(4)})
            }
        })
        .collect();
    let rules: Vec<Value> = (0..rng.below(8))
        .map(|i| {
            let mut rule = match rng.below(7) {
                0 | 1 => json!({"if": lits(rng, 0, 2), "then": lits(rng, 1, 2)}),
                2 => json!({"if": lits(rng, 1, 2), "then_any": lits(rng, 1, 3)}),
                3 => json!({"never": lits(rng, 1, 3)}),
                4 => json!({"any": lits(rng, 1, 3)}),
                5 => {
                    let of = lits(rng, 1, 5);
                    let k = rng.below(of.len() as u64 + 2);
                    match rng.below(3) {
                        0 => json!({"at_most": k, "of": of}),
                        1 => json!({"at_least": k, "of": of}),
                        _ => json!({"exactly": k, "of": of}),
                    }
                }
                _ => {
                    let of = lits(rng, 2, 9);
                    let least = rng.below(3);
                    json!({"at_least": least, "at_most": least + rng.below(3), "of": of})
                }
            };
            if rng.below(4) == 0 {
                rule["trust"] = json!(1 + rng.below(4));
            }
            if rng.below(3) == 0 {
                rule["name"] = json!(format!("r{i}"));
            }
            rule
        })
        .collect();
    let mut request = json!({
        "choices": choices.iter().map(|(name, values)| json!({"name": name, "values": values})).collect::<Vec<_>>(),
        "known": known,
        "assumed": assumed,
        "rules": rules,
        "why": lits(rng, 0, 3),
        "repairs": 1 + rng.below(4),
    });
    if rng.below(5) == 0 {
        request["what_if"] = json!(lits(rng, 1, 1));
    }
    request
}

#[test]
fn answers_match_every_assignment() {
    let mut rng = Rng(0x2545_F491_4F6C_DD1D);
    let mut seen = [0usize; 3];
    let (mut repairs, mut followed, mut opened) = (0usize, 0usize, 0usize);
    for _ in 0..1_500 {
        let request = random_request(&mut rng);
        let v = confront(&request, Limits::DEFAULT, true);
        match v["status"].as_str().unwrap() {
            "consistent" => seen[0] += 1,
            "conflict" => {
                seen[1] += 1;
                repairs += v["repairs"].as_array().unwrap().len();
            }
            _ => seen[2] += 1,
        }
        for reason in v["why"].as_array().into_iter().flatten() {
            match reason["verdict"].as_str().unwrap() {
                "open" => opened += 1,
                _ => followed += 1,
            }
        }
    }
    let on_supposed = ON_SUPPOSED.with(|n| n.get());
    println!(
        "consistent, conflict, contradiction: {seen:?}; repairs {repairs}; explained {followed} \
         ({on_supposed} by a supposition, for want of anything else), open {opened}"
    );
    // Every kind of answer is met often enough for the comparison to mean something.
    assert!(seen.iter().all(|&n| n > 150), "{seen:?}");
    assert!(repairs > 300 && followed > 300 && opened > 300 && on_supposed > 20);
}

/// Short of work, an answer says less and never something false.
#[test]
fn starved_answers_stay_true() {
    let mut rng = Rng(0x9E37_79B9_7F4A_7C15);
    let mut partial = 0usize;
    for round in 0..1_200u64 {
        let request = random_request(&mut rng);
        let scale = 1 + rng.below(40);
        let limits = Limits {
            search: Budget {
                conflicts: 1 + rng.below(4) * scale,
                decisions: 2 + rng.below(8) * scale,
                propagations: 3 + rng.below(30) * scale,
                steps: 20 + rng.below(150) * scale,
            },
            checks: rng.below(200) * scale,
        };
        let v = confront(&request, limits, false);
        let whole = confront(&request, Limits::DEFAULT, true);
        partial += usize::from(v != whole);
        assert!(round < 1_200);
    }
    println!("{partial} answers cut short");
    assert!(partial > 300);
}

#[test]
fn the_same_request_gets_the_same_answer() {
    let mut rng = Rng(77);
    for _ in 0..100 {
        let request = random_request(&mut rng);
        let (theory, first) = answer(request.clone());
        let (_, again) = answer(request);
        assert_eq!(first, again);
        assert_eq!(first.text(&theory), again.text(&theory));
    }
}

/// The checking side reads a scenario against a statement or a rule as the reader does:
/// every item of 600 theories, in every assignment. A scenario the search proposes is
/// accepted on this reading alone, so it is confronted on its own, search aside.
#[test]
fn a_scenario_is_read_as_written() {
    let mut rng = Rng(0xA076_1D64_78BD_642F);
    let (mut held, mut failed) = (0usize, 0usize);
    for _ in 0..600 {
        let request = random_request(&mut rng);
        let reader = Reader::new(&request);
        let (theory, _) = Theory::parse(&request).unwrap();
        // Statements and rules are read in the order they are stated, in both.
        assert_eq!(theory.items.len(), reader.accepts.len(), "{request}");
        let at = |name: &str| reader.atoms.iter().position(|a| a == name);
        for bits in 0..1usize << reader.atoms.len() {
            let on = |name: String| at(&name).is_some_and(|i| bits >> i & 1 == 1);
            let scenario = Scenario {
                claims: theory.claims.iter().map(|c| on(c.clone())).collect(),
                picks: theory
                    .choices
                    .iter()
                    .map(|c| {
                        c.values
                            .iter()
                            .map(|v| on(format!("{}={v}", c.name)))
                            .collect()
                    })
                    .collect(),
            };
            for (item, accepted) in reader.accepts.iter().enumerate() {
                let read = accepted[bits / 64] >> (bits % 64) & 1 == 1;
                assert_eq!(
                    proof::holds(&theory, item, &scenario),
                    read,
                    "{}\n{request}",
                    theory.describe(ItemId(item))
                );
                if read {
                    held += 1;
                } else {
                    failed += 1;
                }
            }
        }
    }
    assert!(held > 100_000 && failed > 100_000, "{held} {failed}");
}

// ---- the answers, read as a model reads them ----

fn door() -> Value {
    json!({
        "known": ["door_locked", "!has_key"],
        "assumed": ["can_enter"],
        "rules": [{"name": "needs key", "if": ["door_locked", "can_enter"], "then": ["has_key"]}],
        "why": ["can_enter"]
    })
}

#[test]
fn a_conflict_names_what_cannot_hold_and_what_to_give_up() {
    let said = text(door());
    assert!(said.starts_with("CONFLICT, proved ("), "{said}");
    for line in [
        "- known \"door_locked\"",
        "- known \"!has_key\"",
        "- assumed \"can_enter\" (trust 1)",
        "- rule 1 (\"needs key\")",
        "None of these can be dropped.",
        "REPAIR, proved the cheapest (cost 1): give up assumed \"can_enter\" (trust 1).",
        "CERTAIN (follows from what is known and the rules alone): !can_enter",
        "WHY can_enter: RULED OUT, certain (",
        "- rule 1 (\"needs key\") — needed: without it, this no longer holds",
    ] {
        assert!(said.contains(line), "{line}\n{said}");
    }
    let (theory, answer) = answer(door());
    assert_eq!(answer.status(), Status::Conflict);
    assert!(answer.known_holds() && answer.cheapest_proved());
    let can_enter = theory.clone().claim("can_enter").unwrap();
    assert_eq!(answer.follows(!can_enter), Some(Level::Certain));
    assert_eq!(answer.follows(can_enter), None);
    let repair = &answer.repairs()[0];
    assert_eq!(
        theory.describe(repair.give_up[0]),
        "assumed \"can_enter\" (trust 1)"
    );
    assert_eq!(theory.trust_of(repair.give_up[0]), Some(1));
}

#[test]
fn what_is_known_can_contradict_itself() {
    let said = text(json!({"known": ["a", "!b"], "assumed": ["c"],
        "rules": [{"if": ["a"], "then": ["b"]}], "why": ["c"]}));
    assert!(said.starts_with("CONTRADICTION, proved ("), "{said}");
    assert!(said.contains("- rule 1 (if a then b)"), "{said}");
    assert!(said.contains("none is an assumption"), "{said}");
    // Nothing else is said: no consequence, no explanation.
    assert!(!said.contains("CERTAIN") && !said.contains("WHY"), "{said}");
}

#[test]
fn what_follows_is_told_apart_from_what_is_only_expected() {
    let request = json!({
        "known": ["rain"],
        "assumed": ["has_umbrella"],
        "rules": [
            {"if": ["rain", "!has_umbrella"], "then": ["wet"]},
            {"if": ["rain", "has_umbrella"], "then": ["!wet"]},
            {"if": ["rain"], "then": ["clouds"]},
            {"if": ["wet"], "then": ["cold"]}
        ],
        "why": ["wet", "clouds", "cold", "sunny"]
    });
    let said = text(request.clone());
    for line in [
        "CONSISTENT: everything stated holds together",
        "CERTAIN (follows from what is known and the rules alone): clouds",
        "EXPECTED (follows once the assumptions hold as well): !wet",
        "WHY wet: RULED OUT, once the assumptions hold (",
        "- assumed \"has_umbrella\" (trust 1) — needed",
        "WHY clouds: FOLLOWS, certain (",
        "WHY cold: OPEN: neither it nor its opposite follows; a checked scenario has it",
        "WHY sunny: OPEN: no statement and no rule mentions it (check the name).",
    ] {
        assert!(said.contains(line), "{line}\n{said}");
    }
    let (theory, answer) = answer(request);
    let v = answer.json(&theory);
    assert_eq!(v["certain"], json!(["rain", "clouds"]));
    assert_eq!(v["expected"], json!(["has_umbrella", "!wet"]));
}

/// Each assumption says a part works; what was observed says the whole does not. The
/// repairs are the candidate causes, the likeliest first.
#[test]
fn the_repairs_of_a_failure_are_its_diagnoses() {
    let request = json!({
        "known": ["power", "!light"],
        "assumed": [
            {"claim": "switch_ok", "trust": 5},
            {"claim": "wire_ok", "trust": 9},
            {"claim": "bulb_ok", "trust": 2}
        ],
        "rules": [
            {"name": "circuit", "if": ["power", "switch_ok", "wire_ok", "bulb_ok"], "then": ["light"]}
        ],
        "repairs": 5
    });
    let said = text(request.clone());
    for line in [
        "REPAIR, proved the cheapest (cost 2): give up assumed \"bulb_ok\" (trust 2).",
        "REPAIR 2 (cost 5): give up assumed \"switch_ok\" (trust 5).",
        "REPAIR 3 (cost 9): give up assumed \"wire_ok\" (trust 9).",
        "NO OTHER REPAIR, proved",
    ] {
        assert!(said.contains(line), "{line}\n{said}");
    }
    let (_, answer) = answer(request);
    assert!(answer.no_other_repair());
    assert_eq!(answer.repairs().len(), 3);
}

#[test]
fn a_rule_can_be_what_is_given_up() {
    let request = json!({
        "known": ["bird", "!flies"],
        "rules": [{"name": "birds fly", "if": ["bird"], "then": ["flies"], "trust": 3}]
    });
    let said = text(request);
    assert!(
        said.contains(
            "REPAIR, proved the cheapest (cost 3): give up rule 1 (\"birds fly\") (trust 3)."
        ),
        "{said}"
    );
    // The same rule, firm: nothing can be given up.
    let said = text(json!({"known": ["bird", "!flies"],
        "rules": [{"name": "birds fly", "if": ["bird"], "then": ["flies"]}]}));
    assert!(said.starts_with("CONTRADICTION"), "{said}");
}

#[test]
fn a_rule_that_can_never_hold_is_evident() {
    let said = text(json!({"rules": [{"at_least": 3, "of": ["a", "b"]}]}));
    assert!(
        said.starts_with("CONTRADICTION, proved (a rule that cannot hold as written)"),
        "{said}"
    );
    assert!(said.contains("- rule 1 (at least 3 of a, b)"), "{said}");
    let said = text(json!({"rules": [{"exactly": 3, "of": ["a", "b"], "trust": 2}]}));
    assert!(
        said.starts_with("CONFLICT, proved (a rule that cannot hold as written)"),
        "{said}"
    );
    assert!(
        said.contains("give up rule 1 (exactly 3 of a, b) (trust 2)"),
        "{said}"
    );
}

#[test]
fn a_choice_takes_one_value_and_says_which() {
    let request = json!({
        "choices": [{"name": "culprit", "values": ["butler", "maid", "cook"]}],
        "known": ["!culprit=cook", "maid_alibi"],
        "rules": [{"name": "alibi", "if": ["maid_alibi"], "then": ["!culprit=maid"]}],
        "why": ["culprit=butler"]
    });
    let said = text(request);
    for line in [
        "CERTAIN (follows from what is known and the rules alone): culprit=butler",
        "WHY culprit=butler: FOLLOWS, certain (",
        "- the choice culprit (exactly one value) — needed",
        "- rule 1 (\"alibi\") — needed",
    ] {
        assert!(said.contains(line), "{line}\n{said}");
    }
    // The values it does not take go without saying.
    assert!(!said.contains("!culprit=maid,"), "{said}");
}

#[test]
fn what_if_is_taken_as_true_and_named_where_it_weighs() {
    let request = json!({
        "known": ["bridge_out"],
        "rules": [{"if": ["bridge_out", "takes_road"], "then": ["late"]}],
        "what_if": ["takes_road"],
        "why": ["late"]
    });
    let said = text(request);
    assert!(
        said.contains("- supposed \"takes_road\" — needed"),
        "{said}"
    );
    assert!(
        said.contains(
            "CERTAIN (follows from what is known and supposed and the rules alone): late"
        ),
        "{said}"
    );
    assert!(
        said.contains("WHY late: FOLLOWS, given what is supposed ("),
        "{said}"
    );
    // What is supposed against what is known is a contradiction that names it.
    let said = text(json!({"known": ["!open"], "what_if": ["open"]}));
    assert!(said.starts_with("CONTRADICTION"), "{said}");
    assert!(said.contains("- supposed \"open\""), "{said}");
}

#[test]
fn nothing_stated_holds_together() {
    for request in [json!({}), json!({"known": [], "rules": [], "why": []})] {
        let (theory, answer) = answer(request);
        assert_eq!(answer.status(), Status::Consistent);
        assert_eq!(
            answer.text(&theory),
            "CONSISTENT: everything stated holds together (one scenario checked against each \
             statement and each rule as written).\n\
             CERTAIN: nothing beyond what is stated as known."
        );
    }
    let answer = Theory::new().resolve(&Query::default(), Limits::QUICK);
    assert!(answer.known_holds() && answer.consequences().is_empty());
}

#[test]
fn a_long_conflict_is_listed_in_part_and_given_whole_as_data() {
    let mut rules = vec![];
    for i in 0..60 {
        rules.push(json!({"if": [format!("c{i}")], "then": [format!("c{}", i + 1)]}));
    }
    let request = json!({"known": ["c0"], "assumed": ["!c60"], "rules": rules, "why": ["c60"]});
    let (theory, answer) = answer(request);
    let conflict = answer.conflict().unwrap();
    assert!(conflict.smallest && conflict.items.len() == 62);
    let said = answer.text(&theory);
    assert!(
        said.contains("- … 22 more in the structured result"),
        "{said}"
    );
    assert_eq!(
        said.lines().filter(|l| l.starts_with("- rule ")).count(),
        // Forty lines of the conflict, two of them statements; forty of what `c60` follows
        // from, one of them a statement.
        38 + 39
    );
    let v = answer.json(&theory);
    let items = v["conflict"]["items"].as_array().unwrap();
    assert_eq!(items.len(), 62);
    // An item of the data is the item the host stated, by its rank.
    for (item, id) in items.iter().zip(&conflict.items) {
        assert_eq!(item["id"], id.index());
        assert_eq!(item["text"], theory.describe(*id));
    }
    assert_eq!(v["why"][0]["from"].as_array().unwrap().len(), 61);
}

#[test]
fn something_else_can_give_what_a_ground_gives() {
    let request = json!({
        "known": ["a", "b"],
        "rules": [{"name": "by a", "if": ["a"], "then": ["c"]}, {"name": "by b", "if": ["b"], "then": ["c"]}],
        "why": ["c"]
    });
    let (theory, answer) = answer(request);
    let reason = &answer.reasons()[0];
    assert_eq!(reason.verdict, Verdict::Follows);
    assert!(reason.smallest && reason.from.len() == 2);
    // Either route is enough: no part of the one reported is needed.
    assert!(reason.from.iter().all(|g| g.needed == Some(false)));
    assert!(
        answer
            .text(&theory)
            .contains("not needed: something else gives it as well")
    );
}

// ---- requests ----

#[test]
fn a_request_that_cannot_be_read_says_what_to_change() {
    for (request, said) in [
        (json!([]), "the arguments are a JSON object"),
        (
            json!({"facts": []}),
            "unknown field \"facts\"; the fields are choices, known",
        ),
        (json!({"known": "a"}), "\"known\": a list of literals"),
        (json!({"known": [1]}), "\"known\": each literal is a string"),
        (
            json!({"known": ["a=b"]}),
            "\"a\" is not a declared choice (no choice is declared",
        ),
        (
            json!({"choices": [{"name": "k", "values": ["x"]}], "known": ["k"]}),
            "\"k\" is a choice: write \"k=<one of its values>\"",
        ),
        (
            json!({"choices": [{"name": "k", "values": ["x"]}], "known": ["k=y"]}),
            "\"y\" is not a value of \"k\" (its values: x)",
        ),
        (
            json!({"choices": [{"name": "k", "values": ["x", "x"]}]}),
            "the value \"x\" is listed twice",
        ),
        (
            json!({"choices": [{"name": "k", "values": []}]}),
            "a list of 1 to 256 names",
        ),
        (
            json!({"choices": [{"name": "k"}]}),
            "\"choices\" lists each choice",
        ),
        (
            json!({"known": ["a"], "choices": {"a": ["x"]}}),
            "\"a\" is a choice",
        ),
        (
            json!({"assumed": [{"claim": "a", "trust": 0}]}),
            "\"trust\" is a whole number from 1 to 1000",
        ),
        (
            json!({"assumed": [{"claim": "a", "weight": 2}]}),
            "unknown field \"weight\"",
        ),
        (
            json!({"assumed": [{"trust": 2}]}),
            "\"claim\" is the literal assumed",
        ),
        (json!({"rules": [{}]}), "rule 1: give one of \"if\""),
        (
            json!({"rules": [{"if": ["a"]}]}),
            "\"if\" goes with \"then\"",
        ),
        (
            json!({"rules": [{"if": ["a"], "then": ["b"], "then_any": ["c"]}]}),
            "\"if\" goes with \"then\" (all hold) or \"then_any\" (one holds), not both",
        ),
        (
            json!({"rules": [{"then": ["b"], "any": ["a"]}]}),
            "\"then\" and \"then_any\" go with \"if\"",
        ),
        (
            json!({"rules": [{"if": ["a"], "then": []}]}),
            "an \"if\" needs something that then holds",
        ),
        (
            json!({"rules": [{"never": ["a"], "any": ["b"]}]}),
            "one rule states one thing; it has never and any",
        ),
        (json!({"rules": [{"at_most": 1}]}), "a count needs \"of\""),
        (
            json!({"rules": [{"any": ["a"], "of": ["b"]}]}),
            "\"of\" goes with \"at_most\"",
        ),
        (
            json!({"rules": [{"exactly": 1, "at_most": 2, "of": ["a"]}]}),
            "\"exactly\" goes alone",
        ),
        (
            json!({"rules": [{"at_least": 2, "at_most": 1, "of": ["a", "b"]}]}),
            "its least no greater than its most",
        ),
        (
            json!({"rules": [{"name": "n", "never": []}]}),
            "rule 1 (\"n\"): a rule needs at least one literal",
        ),
        (
            json!({"rules": [{"any": ["a"], "sure": true}]}),
            "rule 1: unknown field \"sure\"",
        ),
        (
            json!({"rules": [{"any": ["a"], "name": "n".repeat(81)}]}),
            "): a rule's name has 1 to 80 characters",
        ),
        (
            json!({"rules": [{"any": ["a"], "trust": 1001}]}),
            "\"trust\" is a whole number from 1 to 1000",
        ),
        (
            json!({"repairs": 0}),
            "\"repairs\" is a whole number from 1 to 20",
        ),
        (
            json!({"consequences": "no"}),
            "\"consequences\" is true or false",
        ),
        (json!({"known": ["a!b"]}), "a name cannot contain"),
        (json!({"known": [""]}), "a name cannot be empty"),
    ] {
        let error = refused(request.clone());
        assert!(error.contains(said), "{request}: {error}");
    }
    let many: Vec<String> = (0..MAX_WHY + 1).map(|i| format!("c{i}")).collect();
    assert!(refused(json!({"why": many})).contains("at most 32 literals a call"));
}

#[test]
fn a_theory_too_large_to_write_out_is_refused_before_it_is() {
    let of: Vec<String> = (0..3_000).map(|i| format!("c{i}")).collect();
    let error = refused(json!({"rules": [{"name": "half", "at_most": 1_500, "of": of}]}));
    assert!(error.contains("too large once written out"), "{error}");
    assert!(error.contains("rule 1 (\"half\")"), "{error}");
    // A count that large and still writable is answered.
    let of: Vec<String> = (0..300).map(|i| format!("c{i}")).collect();
    let said = text(json!({"rules": [{"at_most": 150, "of": of}], "consequences": false}));
    assert!(said.starts_with("CONSISTENT"), "{said}");
}

// ---- the same theory, built by a host ----

#[test]
fn a_host_builds_the_theory_a_request_states() {
    let mut t = Theory::new();
    let (locked, key, enter) = (
        t.claim("door_locked").unwrap(),
        t.claim("has_key").unwrap(),
        t.claim("can_enter").unwrap(),
    );
    t.known(locked).unwrap();
    t.known(!key).unwrap();
    t.assume(enter, 1).unwrap();
    t.rule(Rule::when([locked, enter]).then([key]).named("needs key"))
        .unwrap();
    let query = Query {
        why: vec![enter],
        ..Query::default()
    };
    let built = t.resolve(&query, Limits::DEFAULT);
    let (read, stated) = answer(door());
    assert_eq!(built, stated);
    assert_eq!(built.text(&t), stated.text(&read));
    assert_eq!(built.json(&t), stated.json(&read));
}

fn assert_unrelated(a: &Answer, t: &Theory) {
    assert!(!a.matches_theory(t));
    let v = a.json(t);
    assert_eq!(v["status"], "open");
    assert_eq!(v["error"], "theory_mismatch");
    assert!(v.get("conflict").is_none());
    assert!(v.get("certain").is_none());
    assert!(v.get("why").is_none());
    assert!(a.text(t).starts_with("UNKNOWN:"));
}

#[test]
fn a_proved_contradiction_cannot_be_projected_onto_other_facts() {
    let (a, answer) = answer(json!({"known": ["x", "!x"]}));
    assert_eq!(answer.status(), Status::Contradiction);
    assert_eq!(answer.json(&a)["conflict"]["proved"], true);
    for known in [json!(["y", "y"]), json!(["x", "x"]), json!([])] {
        let (b, query) = Theory::parse(&json!({"known":known})).unwrap();
        assert_eq!(
            b.resolve(&query, Limits::DEFAULT).status(),
            Status::Consistent
        );
        assert_unrelated(&answer, &b);
    }
}

#[test]
fn a_shared_rule_name_does_not_imply_a_shared_body() {
    let request = |then: &str| {
        json!({"known":["x","!y"],"rules":[
            {"name":"same","if":["x"],"then":[then]}
        ]})
    };
    let (t, a) = answer(request("y"));
    let (different, b) = answer(request("!y"));
    assert_eq!(a.status(), Status::Contradiction);
    assert_eq!(b.status(), Status::Consistent);
    assert_unrelated(&a, &different);
    assert_unrelated(&b, &t);
}

#[test]
fn raw_repair_ids_require_the_answer_snapshot() {
    let mut shared = Theory::new();
    let x = shared.claim("x").unwrap();
    let y = shared.claim("y").unwrap();
    shared.known(x).unwrap();
    let mut host = shared.clone();
    host.assume(!x, 7).unwrap();
    let answer = host.resolve(&Query::default(), Limits::DEFAULT);
    let id = answer.repairs()[0].give_up[0];
    assert!(answer.matches_theory(&host));
    assert_eq!(host.trust_of(id), Some(7));
    assert_eq!(host.origin_of(id), Origin::Host);
    assert_unrelated(&answer, &shared);

    let mut other = shared.clone();
    let different = other.assume(y, 7).unwrap();
    assert_eq!(different.index(), id.index());
    assert_unrelated(&answer, &other);
    let mut changed_cost = shared.clone();
    changed_cost.assume(!x, 3).unwrap();
    assert_unrelated(&answer, &changed_cost);
    let mut call = shared;
    call.begin_call();
    call.assume(!x, 7).unwrap();
    host.begin_call();
    assert_unrelated(&answer, &host);
    assert_unrelated(&host.resolve(&Query::default(), Limits::DEFAULT), &call);
}

#[test]
fn a_rendering_is_bound_to_the_pre_extension_snapshot() {
    let request = json!({"known":["x"],"why":["x"],"choices":[
        {"name":"colour","values":["red","blue"]}
    ]});
    let (mut original, a) = answer(request.clone());
    let saved = original.clone();
    let (rebuilt, _) = Theory::parse(&request).unwrap();
    assert!(a.matches_theory(&saved));
    assert!(a.matches_theory(&rebuilt));
    let view = a.json(&original);
    assert_eq!(view, a.json(&rebuilt));
    assert_eq!(a.text(&saved), a.text(&rebuilt));
    original.begin_guarded_call();
    assert_unrelated(&a, &original);
    let mut extended = saved.clone();
    let x = extended.claim("x").unwrap();
    extended.known(!x).unwrap();
    assert_unrelated(&a, &extended);
    let mut renamed = request;
    renamed["choices"][0]["values"][1] = json!("green");
    let (other, _) = Theory::parse(&renamed).unwrap();
    assert_unrelated(&a, &other);
    assert_eq!(view, a.json(&saved));
}

#[test]
fn a_graph_of_claims_is_a_theory() {
    // Claims with edges: one depends on another, one refutes another, evidence supports.
    let mut t = Theory::new();
    let lit = |t: &mut Theory, name: &str| t.claim(name).unwrap();
    let (cache, exact, lossy, measured) = (
        lit(&mut t, "cache_reusable"),
        lit(&mut t, "codec_exact"),
        lit(&mut t, "codec_lossy"),
        lit(&mut t, "divergence_measured"),
    );
    t.implies(cache, exact).unwrap();
    t.excludes(exact, lossy).unwrap();
    t.rule(
        Rule::when([measured])
            .then([lossy])
            .named("measure")
            .trusted(8),
    )
    .unwrap();
    t.known(measured).unwrap();
    t.assume(cache, 2).unwrap();
    let answer = t.resolve(
        &Query {
            repairs: 4,
            ..Query::default()
        },
        Limits::DEFAULT,
    );
    assert_eq!(answer.status(), Status::Conflict);
    let given_up: Vec<String> = answer
        .repairs()
        .iter()
        .map(|r| format!("{}: {}", r.cost, t.describe(r.give_up[0])))
        .collect();
    assert_eq!(
        given_up,
        [
            "2: assumed \"cache_reusable\" (trust 2)",
            "8: rule 3 (\"measure\") (trust 8)"
        ]
    );
    assert!(answer.cheapest_proved() && answer.no_other_repair());
    assert_eq!(t.origin_of(answer.repairs()[0].give_up[0]), Origin::Host);
}

#[test]
fn a_request_is_bounded_by_what_it_adds_not_by_its_host() {
    // A host states more than any request may.
    let mut host = Theory::new();
    let claims: Vec<Lit> = (0..6_000)
        .map(|i| host.claim(&format!("c{i}")).unwrap())
        .collect();
    for pair in claims.windows(2) {
        host.implies(pair[0], pair[1]).unwrap();
    }
    host.known(claims[0]).unwrap();
    let answer = host.resolve(&Query::default(), Limits::DEFAULT);
    assert_eq!(answer.status(), Status::Consistent);
    assert_eq!(answer.follows(claims[5_999]), Some(Level::Certain));
    assert_eq!(answer.unexamined(), 0);
    // A request read over it is still a request.
    let many: Vec<String> = (0..4_097).map(|i| format!("n{i}")).collect();
    let mut call = host.clone();
    call.begin_guarded_call();
    let error = call.extend(&json!({"known": many})).unwrap_err();
    assert!(error.contains("at most 4096 claims"), "{error}");
    let mut call = host.clone();
    call.begin_guarded_call();
    let query = call
        .extend(&json!({"what_if": ["!c5999"], "consequences": false}))
        .unwrap();
    let said = call.resolve(&query, Limits::DEFAULT).text(&call);
    assert!(said.starts_with("CONTRADICTION"), "{said}");
    // The bound of a request does not outlive it.
    let more: Vec<String> = (0..4_000).map(|i| format!("m{i}")).collect();
    call.extend(&json!({"known": more})).unwrap();
    assert!(Theory::parse(&json!({"known": many})).is_err());
}

#[test]
fn a_literal_of_another_theory_is_refused() {
    let mut big = Theory::new();
    let mut lits = vec![];
    for i in 0..3 {
        lits.push(big.claim(&format!("c{i}")).unwrap());
    }
    big.choice("k", &["x", "y"]).unwrap();
    let pick = big.pick("k", "y").unwrap();
    let mut small = Theory::new();
    let local = small.claim("only").unwrap();
    assert!(small.known(lits[2]).is_err());
    assert!(small.assume(pick, 1).is_err());
    assert!(small.rule(Rule::any([lits[0], lits[2]])).is_err());
    assert!(small.assume(local, 0).is_err());
    assert!(
        small
            .rule(Rule::any([local]).trusted(MAX_TRUST + 1))
            .is_err()
    );
    // Asked to explain one, the answer leaves it out.
    let asked = Query {
        why: vec![lits[2], pick, lits[0], local],
        ..Query::default()
    };
    let answer = small.resolve(&asked, Limits::DEFAULT);
    assert_eq!(answer.reasons().len(), 1);
    assert_eq!(answer.reasons()[0].lit, local);
}

#[test]
fn same_slot_does_not_make_two_claims_the_same() {
    let foreign = Theory::new().claim("green").unwrap();
    let mut t = Theory::new();
    let local = t.claim("red").unwrap();
    assert_ne!(foreign, local);
    assert!(!t.has(foreign) && !t.has(!foreign));
    assert!(t.known(foreign).is_err());
    assert!(t.assume(!foreign, 1).is_err());
    assert!(t.suppose(foreign).is_err());
    assert!(t.implies(local, foreign).is_err());
    assert!(t.excludes(foreign, local).is_err());
    assert!(t.rule(Rule::exactly(1, [local, foreign])).is_err());
    assert_eq!(t.known(local).unwrap().index(), 0);
    let answer = t.resolve(&Query::default(), Limits::DEFAULT);
    assert_eq!(answer.follows(local), Some(Level::Certain));
    assert_eq!(answer.follows(foreign), None);
    assert_eq!(t.name(foreign), "");
    let out_of_bounds = Theory::new();
    assert_eq!(out_of_bounds.name(foreign), "");
}

#[test]
fn clones_share_old_declarations_but_may_diverge() {
    let mut a = Theory::new();
    let shared = a.claim("same").unwrap();
    a.choice("city", &["A", "B"]).unwrap();
    let city = a.pick("city", "B").unwrap();
    let mut b = a.clone();
    assert!(b.has(!shared) && b.has(city));
    assert!(Arc::ptr_eq(&a.claim_declarations, &b.claim_declarations));
    assert_eq!(b.claim("same").unwrap(), shared);
    assert!(Arc::ptr_eq(&a.claim_declarations, &b.claim_declarations));
    let left = a.claim("left").unwrap();
    assert!(!Arc::ptr_eq(&a.claim_declarations, &b.claim_declarations));
    let right = b.claim("right").unwrap();
    assert!(!a.has(right) && !b.has(left));
    a.choice("mode", &["A", "B"]).unwrap();
    b.choice("mode", &["B", "A"]).unwrap();
    let first = a.pick("mode", "A").unwrap();
    assert!(!b.has(first));
    assert!(b.known(!first).is_err());
}

#[test]
fn rejected_domains_leave_no_declaration_or_budget_charge() {
    let mut host = Theory::new();
    host.choice("colour", &["red", "blue"]).unwrap();
    let before = host.resolve(&Query::default(), Limits::DEFAULT);
    for cap in [
        Sizes {
            items: host.items.len(),
            ..HOST
        },
        Sizes {
            literals: host.counted + 1,
            ..HOST
        },
        Sizes {
            encoded: host.encoded,
            ..HOST
        },
    ] {
        let mut t = host.clone();
        t.cap = cap;
        assert!(t.choice("release", &["ok", "pending"]).is_err());
        assert!(t.pick("release", "ok").is_err());
        assert_eq!((t.counted, t.encoded), (host.counted, host.encoded));
        assert!(Arc::ptr_eq(&t.choices, &host.choices));
        assert!(Arc::ptr_eq(&t.items, &host.items));
        assert_eq!(before.json(&t), before.json(&host));
        // Retry at the next free slot. The accepted domain must constrain its values.
        t.cap = HOST;
        t.choice("release", &["ok", "pending"]).unwrap();
        assert_eq!(t.choices.len(), host.choices.len() + 1);
        assert_eq!(t.items.len(), host.items.len() + 1);
        t.known(t.pick("release", "ok").unwrap()).unwrap();
        t.known(t.pick("release", "pending").unwrap()).unwrap();
        let a = t.resolve(&Query::default(), Limits::DEFAULT);
        assert_eq!(a.status(), Status::Contradiction);
        assert!(a.conflict().unwrap().proof.is_some());
    }
}

#[test]
fn equal_rebuilds_share_handles_only_for_matching_declarations() {
    let mut t = Theory::new();
    t.choice("a", &["bc", "d"]).unwrap();
    let bc = t.pick("a", "bc").unwrap();
    let request = json!({"choices":[{"name":"a","values":["bc","d"]}]});
    let (rebuilt, _) = Theory::parse(&request).unwrap();
    assert_eq!(bc, rebuilt.pick("a", "bc").unwrap());
    assert!(rebuilt.has(!bc));
    for (name, values) in [("ab", ["c", "d"]), ("a", ["b", "cd"]), ("a", ["bc", "e"])] {
        let mut other = Theory::new();
        other.choice(name, &values).unwrap();
        assert!(!other.has(bc));
    }
}

// ---- a call over a host's theory ----

fn host() -> Theory {
    let mut t = Theory::new();
    let (locked, key, enter) = (
        t.claim("door_locked").unwrap(),
        t.claim("has_key").unwrap(),
        t.claim("can_enter").unwrap(),
    );
    t.known(locked).unwrap();
    t.known(!key).unwrap();
    t.rule(Rule::when([locked, enter]).then([key]).named("needs key"))
        .unwrap();
    t
}

#[test]
fn a_guarded_call_never_adds_to_what_is_certain() {
    // The call claims to know what the host knows to be false.
    let mut t = host();
    t.begin_guarded_call();
    let query = t
        .extend(
            &json!({"known": ["has_key"], "rules": [{"if": ["has_key"], "then": ["rich"]}],
            "why": ["rich"]}),
        )
        .unwrap();
    let answer = t.resolve(&query, Limits::DEFAULT);
    let said = answer.text(&t);
    assert_eq!(answer.status(), Status::Conflict, "{said}");
    for line in [
        "- known \"!has_key\" [host]",
        "- stated as known \"has_key\", held as an assumption",
        "REPAIR, proved the cheapest (cost 1000): give up stated as known \"has_key\"",
        "CERTAIN (follows from what is known and the rules alone): !can_enter",
        "AFTER THE REPAIR: nothing more follows once the first repair is made.",
        "WHY rich: OPEN: neither it nor its opposite follows even once the first repair is made",
    ] {
        assert!(said.contains(line), "{line}\n{said}");
    }
    let key = t.clone().claim("has_key").unwrap();
    assert_eq!(answer.follows(key), None);
    assert_eq!(answer.follows(!key), Some(Level::Certain));
    assert_eq!(t.origin_of(answer.repairs()[0].give_up[0]), Origin::Call);

    // What it states without conflict is expected, never certain.
    let mut t = host();
    t.begin_guarded_call();
    let query = t
        .extend(&json!({"known": ["tired"], "rules": [{"if": ["tired"], "then": ["sleeps"]}]}))
        .unwrap();
    let answer = t.resolve(&query, Limits::DEFAULT);
    let v = answer.json(&t);
    assert_eq!(v["status"], "consistent");
    assert_eq!(
        v["certain"],
        json!(["door_locked", "!has_key", "!can_enter"])
    );
    assert_eq!(v["expected"], json!(["tired", "sleeps"]));

    // Nor are its rules taken as firm. One that contradicts the host is what gives way,
    // where a firm one would make the host's own facts a contradiction; one that derives
    // something from the host's facts makes it expected, never certain.
    let mut t = host();
    t.begin_guarded_call();
    let query = t
        .extend(&json!({"rules": [
                {"name": "wishful", "if": ["door_locked"], "then": ["has_key"]},
                {"name": "loot", "if": ["door_locked"], "then": ["treasure"]}],
            "why": ["treasure"]}))
        .unwrap();
    let answer = t.resolve(&query, Limits::DEFAULT);
    let said = answer.text(&t);
    assert_eq!(answer.status(), Status::Conflict, "{said}");
    assert!(
        said.contains("give up rule 1 (\"wishful\") (trust 1000)"),
        "{said}"
    );
    assert!(
        said.contains("WHY treasure: FOLLOWS, once the first repair is made ("),
        "{said}"
    );
    let treasure = t.clone().claim("treasure").unwrap();
    assert_eq!(answer.follows(treasure), Some(Level::Repaired));
    let wishful = answer.repairs()[0].give_up[0];
    assert_eq!(
        (t.origin_of(wishful), t.trust_of(wishful)),
        (Origin::Call, Some(MAX_TRUST))
    );
    // A rule the call gives a trust of its own keeps it.
    let mut t = host();
    t.begin_guarded_call();
    t.extend(&json!({"rules": [{"if": ["door_locked"], "then": ["has_key"], "trust": 7}]}))
        .unwrap();
    let answer = t.resolve(&Query::default(), Limits::DEFAULT);
    assert_eq!(answer.repairs()[0].cost, 7);

    // Only what it supposes is taken as said, and named as such.
    let mut t = host();
    t.begin_guarded_call();
    let query = t.extend(&json!({"what_if": ["can_enter"]})).unwrap();
    let said = t.resolve(&query, Limits::DEFAULT).text(&t);
    assert!(said.starts_with("CONTRADICTION"), "{said}");
    assert!(said.contains("- supposed \"can_enter\""), "{said}");
    assert!(said.contains("- rule 1 (\"needs key\") [host]"), "{said}");
}

#[test]
fn a_call_taken_at_its_word_is_told_apart_all_the_same() {
    let mut t = host();
    t.begin_call();
    let query = t.extend(&json!({"known": ["has_key"]})).unwrap();
    let answer = t.resolve(&query, Limits::DEFAULT);
    let said = answer.text(&t);
    assert_eq!(answer.status(), Status::Contradiction, "{said}");
    assert!(said.contains("- known \"!has_key\" [host]"), "{said}");
    assert!(said.contains("- known \"has_key\"\n"), "{said}");
    // A call's rules are counted apart from the host's.
    let mut t = host();
    t.begin_call();
    t.extend(&json!({"rules": [{"never": ["a", "b"]}], "known": ["a", "b"]}))
        .unwrap();
    let said = t.resolve(&Query::default(), Limits::DEFAULT).text(&t);
    assert!(said.contains("- rule 1 (never a, b together)\n"), "{said}");
}

// ---- limits ----

/// `n` pigeons, each in one of `n - 1` holes, no two in the same: no unit propagation
/// settles it, and the search needs more and more conflicts as `n` grows.
fn pigeons(n: usize) -> Value {
    let holes: Vec<String> = (0..n - 1).map(|h| format!("h{h}")).collect();
    let choices: Vec<Value> = (0..n)
        .map(|p| json!({"name": format!("p{p}"), "values": holes}))
        .collect();
    let mut rules = vec![];
    for h in &holes {
        let of: Vec<String> = (0..n).map(|p| format!("p{p}={h}")).collect();
        rules.push(json!({"at_most": 1, "of": of}));
    }
    json!({"choices": choices, "rules": rules, "consequences": false})
}

#[test]
fn a_hard_question_is_left_open_within_small_limits() {
    let request = pigeons(9);
    let (theory, cut) = answer_within(&request, Limits::QUICK);
    assert_eq!(cut.status(), Status::Open);
    assert!(!cut.known_holds());
    let said = cut.text(&theory);
    assert!(
        said.starts_with("UNKNOWN: whether what is known holds together"),
        "{said}"
    );
    // A smaller one is settled, by a proof no propagation gives.
    let (theory, answer) = answer(pigeons(5));
    let said = answer.text(&theory);
    assert_eq!(answer.status(), Status::Contradiction, "{said}");
    let proof = answer.conflict().unwrap().proof;
    // The Harnais judges it when it fits its bounds, by whichever certificate its route
    // finds first: a replayed proof, or a counting argument where it reads one.
    if cfg!(feature = "harness") {
        assert!(matches!(proof, Some(Checker::Harnais(_))), "{said}");
    } else {
        assert_eq!(proof, Some(Checker::Replay), "{said}");
    }
}

#[test]
fn consequences_left_unexamined_are_counted() {
    // A chain follows by propagation, at no search at all. A claim that is ruled out
    // whichever way two others fall is not: each of these needs a search of its own, with
    // a decision and a conflict in it. (A scenario of the whole needs none: nothing held
    // is one.)
    let mut rules = vec![];
    for i in 0..400 {
        rules.push(json!({"if": [format!("c{i}")], "then": [format!("c{}", i + 1)]}));
    }
    for i in 0..300 {
        for (b, d) in [("", ""), ("", "!"), ("!", ""), ("!", "!")] {
            rules.push(json!({"any": [format!("!a{i}"), format!("{b}b{i}"), format!("{d}d{i}")]}));
        }
    }
    let request = json!({"known": ["c0"], "rules": rules});
    // Conflicts enough for some of the searches and not all. (Steps were the measure when
    // each search decided every assumption anew; the trail is kept between searches now,
    // and a search here costs a few steps.)
    let tight = Limits {
        search: Budget {
            conflicts: 150,
            ..Limits::DEFAULT.search
        },
        ..Limits::DEFAULT
    };
    let (theory, cut) = answer_within(&request, tight);
    assert_eq!(cut.status(), Status::Consistent);
    let by_search = |answer: &Answer| {
        answer
            .consequences()
            .iter()
            .filter(|c| c.proof != Some(Checker::Propagation))
            .count()
    };
    assert_eq!(cut.consequences().len() - by_search(&cut), 401);
    assert!(cut.unexamined() > 0 && by_search(&cut) > 0);
    assert!(
        cut.text(&theory)
            .contains("more literals were not examined")
    );
    assert!(cut.consequences().iter().all(|c| c.proof.is_some()));
    let (_, whole) = answer(request);
    assert_eq!(whole.unexamined(), 0);
    assert_eq!((whole.consequences().len(), by_search(&whole)), (701, 300));
    // What was found by search and what was left: at most the nine hundred in doubt.
    println!(
        "{} found by search, {} left unexamined",
        by_search(&cut),
        cut.unexamined()
    );
    assert!(by_search(&cut) + cut.unexamined() <= 900);
}

// ---- the checks of the repairs, on their own ----

#[test]
fn the_counts_behind_a_repair_agree_with_every_subset() {
    let mut rng = Rng(0xD1B5_4A32_D192_ED03);
    let (mut apart, mut alone) = (0, 0);
    for round in 0..3_400 {
        // Most over a handful of members; one in eight over a dozen, with more cores, thin
        // ones, so that many share nothing and many have a single member.
        let wide = round % 8 == 7;
        let n = 1 + rng.below(if wide { 12 } else { 7 }) as usize;
        let weights: Vec<u64> = (0..n).map(|_| 1 + rng.below(5)).collect();
        let cores: Vec<Vec<usize>> = (0..1 + rng.below(if wide { 9 } else { 5 }))
            .map(|_| {
                let thin = if wide { 6 } else { 3 };
                let mut core: Vec<usize> = (0..n).filter(|_| rng.below(thin) == 0).collect();
                if core.is_empty() {
                    core.push(rng.below(n as u64) as usize);
                }
                core
            })
            .collect();
        alone += cores.iter().filter(|core| core.len() == 1).count();
        apart += cores
            .iter()
            .filter(|core| {
                let shares = |other: &&Vec<usize>| other.iter().any(|g| core.contains(g));
                cores.iter().filter(shares).count() == 1
            })
            .count();
        let sets: Vec<Vec<usize>> = (0..1u32 << n)
            .map(|mask| (0..n).filter(|i| mask >> i & 1 == 1).collect())
            .collect();
        let cost = |set: &Vec<usize>| set.iter().map(|&g| weights[g]).sum::<u64>();
        let hitting: Vec<&Vec<usize>> = sets
            .iter()
            .filter(|set| {
                cores
                    .iter()
                    .all(|core| core.iter().any(|g| set.contains(g)))
            })
            .collect();
        let least = hitting.iter().map(|set| cost(set)).min().unwrap();
        let mut found: Vec<Vec<usize>> = vec![];
        let mut fuel = u64::MAX;
        // One after the other, each the cheapest that holds none of those before.
        loop {
            let allowed = |set: &&&Vec<usize>| {
                !found
                    .iter()
                    .any(|r: &Vec<usize>| r.iter().all(|g| set.contains(g)))
            };
            let truth = hitting.iter().filter(allowed).map(|set| cost(set)).min();
            let next = proof::cheapest_hitting(&cores, &weights, &found, &mut fuel).unwrap();
            assert_eq!(
                next.as_ref().map(cost),
                truth,
                "{cores:?} {weights:?} {found:?}"
            );
            // The very set the hunt gave before it was bounded: among sets of one cost,
            // the same one, whichever of the two hunts is asked, few cores or many.
            let before = plain_hunt(&cores, &weights, &found);
            assert_eq!(next, before, "{cores:?} {weights:?} {found:?}");
            for hunted in [proof::hunted_plainly, proof::hunted_by_groups] {
                let set = hunted(&cores, &weights, &found, &mut fuel).unwrap();
                assert_eq!(set, before, "{cores:?} {weights:?} {found:?}");
            }
            let none = proof::none_other(&cores, &found, n, &mut fuel).unwrap();
            assert_eq!(none, truth.is_none(), "{cores:?} {found:?}");
            let Some(next) = next else { break };
            assert!(
                cores
                    .iter()
                    .all(|core| core.iter().any(|g| next.contains(g)))
            );
            found.push(next);
        }
        for bound in 0..least + 3 {
            let none = proof::none_cheaper(&cores, &weights, bound, &mut fuel).unwrap();
            assert_eq!(none, bound <= least, "{cores:?} {weights:?} {bound}");
        }
        // Out of fuel, nothing is said.
        assert_eq!(proof::cheapest_hitting(&cores, &weights, &[], &mut 0), None);
        assert_eq!(proof::none_cheaper(&cores, &weights, least, &mut 0), None);
        assert_eq!(proof::none_other(&cores, &found, n, &mut 0), None);
    }
    println!("{apart} cores that share no member with another, {alone} of a single member");
    assert!(apart > 2_000 && alone > 2_000);
}

/// The cheapest set that meets every core and holds none of `found`, the way it was
/// hunted before any bound: the narrowest core first, its members from the cheapest, and
/// nothing cut but what already costs as much as the best. What [`proof::cheapest_hitting`]
/// gives is compared with it, set for set.
fn plain_hunt(cores: &[Vec<usize>], weights: &[u64], found: &[Vec<usize>]) -> Option<Vec<usize>> {
    fn go(
        cores: &[Vec<usize>],
        weights: &[u64],
        found: &[Vec<usize>],
        taken: &mut Vec<usize>,
        cost: u64,
        best: &mut Option<(u64, Vec<usize>)>,
    ) {
        let open = cores
            .iter()
            .filter(|core| !core.iter().any(|g| taken.contains(g)))
            .min_by_key(|core| core.len());
        let Some(core) = open else {
            if !found.iter().any(|r| r.iter().all(|g| taken.contains(g))) {
                let mut set = taken.clone();
                set.sort_unstable();
                *best = Some((cost, set));
            }
            return;
        };
        let mut members = core.clone();
        members.sort_unstable_by_key(|&g| (weights[g], g));
        for g in members {
            let next = cost + weights[g];
            if best.as_ref().is_some_and(|(best, _)| next >= *best) {
                break;
            }
            taken.push(g);
            go(cores, weights, found, taken, next, best);
            taken.pop();
        }
    }
    let mut best = None;
    go(cores, weights, found, &mut vec![], 0, &mut best);
    best.map(|(_, set)| set)
}

/// Conflicts that share nothing are counted one after the other, not one times the other:
/// four hundred pairs, twenty thousand single members, and a few that overlap. The cost
/// alone, as the only bound, left 2^400 sets to try; the fuel of a call ran out at thirty
/// pairs. And a single member is no level of its own: twenty thousand of them, one inside
/// the other, are more than the counting goes through.
#[test]
fn conflicts_apart_are_counted_one_after_the_other() {
    let pairs = 400usize;
    // Members 2i and 2i+1 for pair i, then one member each for the single ones, then six
    // that three cores share two by two.
    let mut weights = vec![];
    let mut cores: Vec<Vec<usize>> = vec![];
    for i in 0..pairs {
        weights.extend([2 + (i % 3) as u64, 4]);
        cores.push(vec![2 * i, 2 * i + 1]);
    }
    // Fifty of them for each pair: what is ruled out outright comes by the thousand.
    let singles = 50 * pairs;
    for i in 0..singles {
        weights.push(1 + (i % 4) as u64);
        cores.push(vec![2 * pairs + i]);
    }
    let shared = weights.len();
    weights.extend([5, 1, 5, 1, 5, 9]);
    cores.push(vec![shared, shared + 1, shared + 2]);
    cores.push(vec![shared + 2, shared + 3, shared + 4]);
    cores.push(vec![shared + 4, shared + 5, shared]);
    // The cheaper of each pair, every single member, and for the three that overlap the
    // member two of them share with the cheapest of the third: 5 and 1.
    let single: u64 = (0..singles).map(|i| 1 + (i % 4) as u64).sum();
    let least = (0..pairs).map(|i| 2 + (i % 3) as u64).sum::<u64>() + single + 5 + 1;
    let cost = |set: &Vec<usize>| set.iter().map(|&g| weights[g]).sum::<u64>();
    let start = 100_000_000u64;
    let mut fuel = start;
    let first = proof::cheapest_hitting(&cores, &weights, &[], &mut fuel)
        .expect("within the fuel")
        .expect("a set");
    assert_eq!(cost(&first), least);
    assert!(
        cores
            .iter()
            .all(|core| core.iter().any(|g| first.contains(g)))
    );
    assert_eq!(
        proof::none_cheaper(&cores, &weights, least, &mut fuel),
        Some(true)
    );
    assert_eq!(
        proof::none_cheaper(&cores, &weights, least + 1, &mut fuel),
        Some(false)
    );
    // The next one differs from the first where it costs least to. One pair in three has
    // two members of one weight: at no cost at all, which is what let the hunt wander.
    let found = vec![first];
    let second = proof::cheapest_hitting(&cores, &weights, &found, &mut fuel)
        .expect("within the fuel")
        .expect("another set");
    assert_eq!(cost(&second), least);
    assert!(
        cores
            .iter()
            .all(|core| core.iter().any(|g| second.contains(g)))
    );
    assert!(!found[0].iter().all(|g| second.contains(g)));
    assert_eq!(
        proof::none_other(&cores, &found, weights.len(), &mut fuel),
        Some(false)
    );
    println!("{} of fuel for {} cores", start - fuel, cores.len());

    // The two recounts call themselves once a core: past two thousand deep they say
    // nothing, as when the fuel runs out, rather than go as deep as a stack may not hold.
    let deep = 3_000usize;
    let chained: Vec<Vec<usize>> = (0..deep).map(|i| vec![i, i + 1]).collect();
    let ones = vec![1u64; deep + 1];
    let mut fuel = start;
    assert_eq!(
        proof::none_cheaper(&chained, &ones, deep as u64, &mut fuel),
        None
    );
    let apart: Vec<Vec<usize>> = (0..deep).map(|i| vec![2 * i, 2 * i + 1]).collect();
    let evens = vec![(0..deep).map(|i| 2 * i).collect::<Vec<usize>>()];
    let mut fuel = start;
    assert_eq!(proof::none_other(&apart, &evens, 2 * deep, &mut fuel), None);
    assert!(start - fuel < 20_000_000, "{}", start - fuel);
}

#[test]
fn a_refutation_by_propagation_is_its_own_proof() {
    let full = || (Limits::DEFAULT.search, Limits::DEFAULT.checks, 0u64);
    // A chain of implications, its ends contradicted, in any order.
    let mut clauses: Vec<Vec<i32>> = (1..40).map(|v| vec![-v, v + 1]).collect();
    clauses.push(vec![1]);
    clauses.push(vec![-40]);
    for turn in 0..clauses.len() {
        clauses.rotate_left(1);
        let (mut left, mut checks, mut spent) = full();
        let by = proof::refute(40, &clauses, &mut left, &mut checks, &mut spent);
        assert_eq!(by, Some(Checker::Replay), "{turn}");
        // No search was needed, and the replay was paid for.
        assert_eq!((left, spent), (Limits::DEFAULT.search, 0));
        assert!(checks < Limits::DEFAULT.checks);
    }
    // One clause less and there is a model: nothing is certified.
    clauses.pop();
    let (mut left, mut checks, mut spent) = full();
    assert_eq!(
        proof::refute(40, &clauses, &mut left, &mut checks, &mut spent),
        None
    );
    // An empty clause needs no replay at all.
    let (mut left, mut checks, mut spent) = full();
    let by = proof::refute(1, &[vec![1], vec![]], &mut left, &mut checks, &mut spent);
    assert_eq!(
        (by, checks),
        (Some(Checker::Evident), Limits::DEFAULT.checks)
    );
    // What needs a search gets a proof written and replayed, or the Harnais's verdict.
    // Three claims all equal, one of them true, one of them false.
    let square = [
        vec![1, 2, 3],
        vec![-1, 2],
        vec![-2, 3],
        vec![-3, 1],
        vec![-1, -2, -3],
    ];
    let (mut left, mut checks, mut spent) = full();
    let by = proof::refute(3, &square, &mut left, &mut checks, &mut spent);
    if cfg!(feature = "harness") {
        assert_eq!(by, Some(Checker::Harnais(Certificate::Rup)));
    } else {
        assert_eq!(by, Some(Checker::Replay));
    }
    assert!(spent > 0);
    // Without work left, nothing is certified.
    let (_, mut checks, mut spent) = full();
    let mut none = Budget {
        conflicts: 0,
        ..Limits::DEFAULT.search
    };
    assert_eq!(
        proof::refute(3, &square, &mut none, &mut checks, &mut spent),
        None
    );
}

/// The literals a request states in a field, as written.
fn stated(request: &Value, field: &str) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for item in request[field].as_array().into_iter().flatten() {
        if let Some(text) = item.as_str().or_else(|| item["claim"].as_str()) {
            out.insert(text.trim().to_string());
        }
    }
    out
}

/// What an answer gives as certain and proved, by name.
fn certain(theory: &Theory, answer: &Answer) -> BTreeSet<String> {
    answer
        .consequences()
        .iter()
        .filter(|c| c.level == Level::Certain && c.proof.is_some())
        .map(|c| theory.name(c.lit))
        .collect()
}

/// A bound call never adds to what is certain. Over random hosts and random calls, what the
/// bound answer gives as certain is certain for the host alone — the host and what the call
/// supposes, answered without the call's statements, rules and choices — and nothing certain
/// for the host is missing except what the call itself states. The host alone is the free
/// reading, which `answers_match_every_assignment` confronts with every assignment.
#[test]
fn a_bound_call_is_as_certain_as_its_host_alone() {
    let mut rng = Rng(0x0b07_dca1_1ed5);
    let (mut answered, mut in_conflict, mut with_choice, mut certain_seen) = (0, 0, 0, 0);
    let mut new_conflicts = 0;
    for _ in 0..4_000 {
        let mut host_request = random_request(&mut rng);
        for field in ["why", "what_if", "repairs"] {
            host_request.as_object_mut().unwrap().remove(field);
        }
        let Ok((host, _)) = Theory::parse(&host_request) else {
            continue;
        };
        // A call written like any request, over the host's own names; one in three also
        // declares a choice of its own, of one to three values, and states a value of it.
        let mut call = random_request(&mut rng);
        let fields = call.as_object_mut().unwrap();
        fields.remove("choices");
        let own_choice = rng.below(3) == 0;
        if own_choice {
            let values: Vec<String> = (0..1 + rng.below(3)).map(|v| format!("w{v}")).collect();
            fields.insert(
                "choices".into(),
                json!([{"name": "of_the_call", "values": values}]),
            );
            fields["known"]
                .as_array_mut()
                .unwrap()
                .push(json!("of_the_call=w0"));
        }
        let supposed = call.get("what_if").cloned().unwrap_or_else(|| json!([]));

        let mut bound = host.clone();
        bound.begin_guarded_call();
        let Ok(query) = bound.extend(&call) else {
            continue;
        };
        let query = Query {
            consequences: true,
            ..query
        };
        let answer = bound.resolve(&query, Limits::DEFAULT);

        let mut alone = host.clone();
        alone.begin_guarded_call();
        let Ok(query) = alone.extend(&json!({"what_if": supposed})) else {
            continue;
        };
        let reference = alone.resolve(&query, Limits::DEFAULT);

        let (got, expected) = (certain(&bound, &answer), certain(&alone, &reference));
        let added: Vec<&String> = got.difference(&expected).collect();
        assert!(
            added.is_empty(),
            "the call made {added:?} certain\nhost {host_request}\ncall {call}"
        );
        let said: BTreeSet<String> = ["known", "assumed", "what_if"]
            .iter()
            .flat_map(|field| stated(&call, field))
            .collect();
        let lost: Vec<&String> = expected
            .difference(&got)
            .filter(|name| !said.contains(*name))
            .collect();
        assert!(
            lost.is_empty(),
            "the call hid {lost:?}\nhost {host_request}\ncall {call}"
        );
        answered += 1;
        if answer.status() == Status::Conflict {
            in_conflict += 1;
            // Keep the call's what_if fixed. A conflict already present in
            // this reference says nothing about the effect of the other items.
            match reference.status() {
                Status::Consistent => new_conflicts += 1,
                Status::Conflict => {}
                status => panic!("unexpected reference {status:?} for {host_request} and {call}"),
            }
        }
        with_choice += usize::from(own_choice);
        certain_seen += expected.len();
    }
    println!(
        "{answered} answered, {in_conflict} in conflict ({new_conflicts} new), {with_choice} with a choice, {certain_seen} certain"
    );
    // The run means something: many calls answered, many new conflicts, many
    // with a choice of their own, and hosts with something certain to protect.
    assert!(
        answered > 1_000 && new_conflicts > 300 && with_choice > 200 && certain_seen > 1_000,
        "{answered} answered, {in_conflict} in conflict ({new_conflicts} new), {with_choice} with a choice, {certain_seen} certain"
    );
}

/// In a bound call the first repair takes as little as possible from the host, then as little
/// as possible from the call. Small hosts and calls are written so that this test reads them
/// by itself — every assignment, every set of statements given up — and what it finds is the
/// rank the module's first repair must have. Nothing of the module is used to know the answer.
#[test]
fn a_bound_repair_takes_from_the_call_before_the_host() {
    type L = (usize, bool);
    let text = |(claim, sign): L| format!("{}c{claim}", if sign { "" } else { "!" });
    let holds = |assign: u32, (claim, sign): L| ((assign >> claim) & 1 == 1) == sign;
    let mut rng = Rng(0x0005_ca11_f125_7000);
    let (mut conflicts, mut host_loses, mut sum_would_differ) = (0, 0, 0);
    for _ in 0..3_000 {
        let claims = 3 + rng.below(4) as usize;
        let lit = |rng: &mut Rng| -> L { (rng.below(claims as u64) as usize, rng.flip()) };
        let distinct = |rng: &mut Rng, most: u64| -> Vec<L> {
            let mut out: Vec<L> = (0..rng.below(most + 1)).map(|_| lit(rng)).collect();
            out.sort_unstable();
            out.dedup();
            out
        };
        let known = distinct(&mut rng, 1);
        // `true`: if the first then the second; `false`: never both.
        let rules: Vec<(bool, L, L)> = (0..1 + rng.below(4))
            .map(|_| (rng.flip(), lit(&mut rng), lit(&mut rng)))
            .collect();
        let of_host: Vec<(L, u64)> = distinct(&mut rng, 3)
            .into_iter()
            .map(|l| (l, 1 + rng.below(5)))
            .collect();
        let said = distinct(&mut rng, 2);
        let held: Vec<(L, u64)> = distinct(&mut rng, 2)
            .into_iter()
            .map(|l| (l, 1 + rng.below(5)))
            .collect();

        // Read by this test alone.
        let firm = |assign: u32| {
            known.iter().all(|&l| holds(assign, l))
                && rules.iter().all(|&(then, a, b)| {
                    if then {
                        !holds(assign, a) || holds(assign, b)
                    } else {
                        !(holds(assign, a) && holds(assign, b))
                    }
                })
        };
        if !(0u32..1 << claims).any(firm) {
            continue;
        }
        // Each statement that can be given up: its literal, what the host loses, what the call loses.
        let mut loose: Vec<(L, u64, u64)> = of_host.iter().map(|&(l, t)| (l, t, 0)).collect();
        loose.extend(said.iter().map(|&l| (l, 0, 1000)));
        loose.extend(held.iter().map(|&(l, t)| (l, 0, t)));
        let mut best: Option<(u64, u64)> = None;
        let mut least_sum = u64::MAX;
        let mut optimal = Vec::new();
        for given_up in 0u32..1 << loose.len() {
            let kept = |assign: u32| {
                loose
                    .iter()
                    .enumerate()
                    .all(|(i, &(l, _, _))| (given_up >> i) & 1 == 1 || holds(assign, l))
            };
            if !(0u32..1 << claims).any(|assign| firm(assign) && kept(assign)) {
                continue;
            }
            let lost = loose
                .iter()
                .enumerate()
                .filter(|(i, _)| (given_up >> i) & 1 == 1)
                .fold((0, 0), |(h, c), (_, &(_, host, call))| (h + host, c + call));
            if best.is_none_or(|b| lost < b) {
                best = Some(lost);
                optimal.clear();
            }
            if best == Some(lost) {
                optimal.push(given_up);
            }
            least_sum = least_sum.min(lost.0 + lost.1);
        }
        let best = best.expect("giving everything up leaves the firm part, which holds");

        // The same pair, through the module.
        let rule = |&(then, a, b): &(bool, L, L)| {
            if then {
                json!({"if": [text(a)], "then": [text(b)]})
            } else {
                json!({"never": [text(a), text(b)]})
            }
        };
        let trusted = |&(l, t): &(L, u64)| json!({"claim": text(l), "trust": t});
        let host_request = json!({
            "known": known.iter().map(|&l| text(l)).collect::<Vec<_>>(),
            "assumed": of_host.iter().map(trusted).collect::<Vec<_>>(),
            "rules": rules.iter().map(rule).collect::<Vec<_>>(),
        });
        let call = json!({
            "known": said.iter().map(|&l| text(l)).collect::<Vec<_>>(),
            "assumed": held.iter().map(trusted).collect::<Vec<_>>(),
            "repairs": 1,
            "consequences": false,
        });
        let (host, _) = Theory::parse(&host_request).expect("the host reads");
        let mut bound = host.clone();
        bound.begin_guarded_call();
        let query = bound.extend(&call).expect("the call reads");
        let answer = bound.resolve(&query, Limits::DEFAULT);
        let shown = || format!("host {host_request}\ncall {call}");
        if best == (0, 0) {
            assert_eq!(answer.status(), Status::Consistent, "{}", shown());
            continue;
        }
        assert_eq!(answer.status(), Status::Conflict, "{}", shown());
        let repair = answer
            .repairs()
            .first()
            .expect("a conflict comes with a repair");
        // A rank alone can also belong to a withdrawal that leaves a conflict.
        // Match statements to input positions, independently of the order returned.
        // Only the host has firm items here: known before assumptions, rules after.
        let mut mask = 0u32;
        for item in &repair.give_up {
            let at = item
                .index()
                .checked_sub(known.len())
                .expect("no known item");
            let index = if at < of_host.len() {
                at
            } else {
                assert!(at >= of_host.len() + rules.len(), "{}", shown());
                at - rules.len()
            };
            assert!(index < loose.len(), "{}", shown());
            assert_eq!(mask & (1 << index), 0, "duplicate withdrawal: {}", shown());
            mask |= 1 << index;
        }
        assert!(
            optimal.contains(&mask),
            "invalid withdrawal {mask}: {}",
            shown()
        );
        let lost = repair.give_up.iter().fold((0, 0), |(h, c), &item| {
            let trust = u64::from(bound.trust_of(item).expect("only what can be given up is"));
            match bound.origin_of(item) {
                Origin::Host => (h + trust, c),
                Origin::Call => (h, c + trust),
            }
        });
        assert_eq!(lost, best, "{}", shown());
        assert_eq!(repair.cost, lost.0 + lost.1, "{}", shown());
        assert!(answer.cheapest_proved(), "{}", shown());
        conflicts += 1;
        host_loses += usize::from(best.0 > 0);
        sum_would_differ += usize::from(best.0 + best.1 > least_sum);
    }
    println!(
        "{conflicts} conflicts, {host_loses} where the host loses, {sum_would_differ} where the bare sum would choose otherwise"
    );
    // The run means something: conflicts, some the host cannot escape, and many where
    // ranking by the bare sum of trusts would have taken from the host instead.
    assert!(
        conflicts > 500 && host_loses > 50 && sum_would_differ > 100,
        "{conflicts} conflicts, {host_loses} where the host loses, {sum_would_differ} discriminating"
    );
}

/// A value no well-formed request holds at that place, or a well-formed one out of place.
/// The claim or the choice a literal is about, as these tests read a request.
#[cfg(feature = "harness")]
fn about(literal: &str) -> String {
    let body = literal.trim_start();
    let body = body.strip_prefix('!').unwrap_or(body);
    body.split('=').next().unwrap_or(body).trim().to_string()
}

/// Every literal a host or a call writes, rule by rule and statement by statement.
#[cfg(feature = "harness")]
fn written(request: &Value) -> Vec<Vec<String>> {
    let texts = |v: &Value| -> Vec<String> {
        let list = v.as_array().cloned().unwrap_or_default();
        list.iter().filter_map(|l| l.as_str().map(about)).collect()
    };
    let mut out: Vec<Vec<String>> = vec![];
    for key in ["known", "what_if", "why"] {
        out.extend(texts(&request[key]).into_iter().map(|name| vec![name]));
    }
    for held in request["assumed"].as_array().cloned().unwrap_or_default() {
        out.extend(held["claim"].as_str().map(|l| vec![about(l)]));
    }
    for rule in request["rules"].as_array().cloned().unwrap_or_default() {
        let mut names = vec![];
        for key in ["if", "then", "then_any", "never", "any", "of"] {
            names.extend(texts(&rule[key]));
        }
        out.push(names);
    }
    if let Some(choices) = request["choices"].as_object() {
        out.extend(choices.keys().map(|name| vec![name.clone()]));
    }
    out
}

/// A text without the rank of its rules, and with one wording for a first repair.
#[cfg(feature = "harness")]
fn unranked(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(at) = rest.find("rule ") {
        out.push_str(&rest[..at + 5]);
        rest = rest[at + 5..].trim_start_matches(|c: char| c.is_ascii_digit());
    }
    out.push_str(rest);
    out.replace("proved optimal in this order", "proved the cheapest")
        .replace("optimality unproved", "the cheapest found, not proved so")
}
/// An answer without what depends on where a statement stands in its theory.
#[cfg(feature = "harness")]
fn alike(value: &Value) -> Value {
    match value {
        Value::String(text) => Value::String(unranked(text)),
        Value::Array(values) => values.iter().map(alike).collect(),
        Value::Object(fields) => fields
            .iter()
            .filter(|(key, _)| !["id", "rule", "scope", "conflicts"].contains(&key.as_str()))
            .map(|(key, value)| (key.clone(), alike(value)))
            .collect::<serde_json::Map<String, Value>>()
            .into(),
        other => other.clone(),
    }
}

/// What a statement or a rule asks as "one of these": its clauses, each a set of claims
/// with the way each is wanted; `None` where it does not come to that.
#[cfg(feature = "harness")]
type Asked = Option<Vec<BTreeSet<(String, bool)>>>;

/// What each statement and rule of a host's request asks, when it is never given up and
/// comes to "one of these" over claims: per place among what the request writes
/// ([`written`]), its clauses, each a set of claims with the way each is wanted. `None`
/// for what is held with a trust, for a count, for a choice and for a value of one, and
/// for a rule that cannot hold whatever the claims are.
#[cfg(feature = "harness")]
fn firm_clauses(request: &Value) -> Vec<Asked> {
    let way = |literal: &Value| -> Option<(String, bool)> {
        let literal = literal.as_str()?.trim_start();
        (!literal.contains('=')).then(|| (about(literal), !literal.starts_with('!')))
    };
    let list = |v: &Value| v.as_array().cloned().unwrap_or_default();
    // The literals of a list, each wanted as written or the other way.
    let ways = |v: &Value, as_written: bool| -> Option<Vec<(String, bool)>> {
        let all = list(v);
        let each = all
            .iter()
            .map(|l| way(l).map(|(n, holds)| (n, holds == as_written)));
        each.collect()
    };
    let one = |clause: Vec<(String, bool)>| vec![clause];
    assert!(request.get("what_if").is_none() && request.get("why").is_none());
    type Listed = Option<Vec<Vec<(String, bool)>>>;
    let mut out: Vec<Listed> = vec![];
    for literal in list(&request["known"]) {
        out.push(way(&literal).map(|stated| one(vec![stated])));
    }
    out.extend(list(&request["assumed"]).iter().map(|_| None));
    for rule in list(&request["rules"]) {
        let has = |key: &str| rule.get(key).is_some();
        let unless = || ways(&rule["if"], false);
        out.push(match () {
            () if has("trust") => None,
            // Each of them, unless one of the conditions fails.
            () if has("then") => unless()
                .zip(ways(&rule["then"], true))
                .map(|(unless, then)| {
                    let each = then.into_iter();
                    each.map(|l| unless.iter().cloned().chain([l]).collect())
                        .collect()
                }),
            () if has("then_any") => unless()
                .zip(ways(&rule["then_any"], true))
                .map(|(unless, any)| one(unless.into_iter().chain(any).collect())),
            () if has("never") => ways(&rule["never"], false).map(one),
            () if has("any") => ways(&rule["any"], true).map(one),
            () => None,
        });
    }
    let choices = request["choices"].as_object().map_or(0, |c| c.len());
    out.extend((0..choices).map(|_| None));
    let sets = out.into_iter().map(|asked| {
        let clauses: Vec<BTreeSet<(String, bool)>> = asked?
            .into_iter()
            .map(|clause| clause.into_iter().collect())
            .collect();
        if clauses.iter().any(BTreeSet::is_empty) {
            return None;
        }
        // A clause that wants a claim both ways asks nothing.
        let asks = |clause: &BTreeSet<(String, bool)>| {
            !clause
                .iter()
                .any(|(name, way)| clause.contains(&(name.clone(), !way)))
        };
        Some(clauses.into_iter().filter(asks).collect())
    });
    sets.collect()
}

/// Each claim a place of a host's request speaks of, with the way it would give it: as it
/// is written, the other way for a condition and for what never holds together, and `None`
/// for a count, which may give it either way. Read here by the test itself.
#[cfg(feature = "harness")]
fn ways(request: &Value) -> Vec<Vec<(String, Option<bool>)>> {
    let list = |v: &Value| v.as_array().cloned().unwrap_or_default();
    let read = |literals: Vec<Value>, way: &dyn Fn(bool) -> Option<bool>| {
        let literals = literals
            .into_iter()
            .filter_map(|l| l.as_str().map(str::to_string));
        let claims = literals.filter(|l| !l.contains('='));
        claims
            .map(|l| (about(&l), way(!l.trim_start().starts_with('!'))))
            .collect::<Vec<_>>()
    };
    let mut out: Vec<Vec<(String, Option<bool>)>> = vec![];
    for literal in list(&request["known"]) {
        out.push(read(vec![literal], &Some));
    }
    for held in list(&request["assumed"]) {
        out.push(read(vec![held["claim"].clone()], &Some));
    }
    for rule in list(&request["rules"]) {
        let mut of = vec![];
        for key in ["then", "then_any", "any"] {
            of.extend(read(list(&rule[key]), &Some));
        }
        for key in ["if", "never"] {
            of.extend(read(list(&rule[key]), &|holds| Some(!holds)));
        }
        of.extend(read(list(&rule["of"]), &|_| None));
        out.push(of);
    }
    out.extend((0..request["choices"].as_object().map_or(0, |c| c.len())).map(|_| vec![]));
    out
}

/// What a host's request holds for certain, read here by the test itself: the claims it
/// holds as known, one way only, and those its firm rules then give from them, however
/// far, or those of them only that do not hold. None of them links anything. A place is where a statement
/// or a rule stands among what the request writes ([`written`]).
#[cfg(feature = "harness")]
struct Sure {
    /// Each claim that is certain, with whether it holds.
    is: BTreeMap<String, bool>,
    /// The places each follows from, all the way back: the statements that hold it as
    /// known, or the rule that gives it with what the claims it gives it by follow from.
    on: BTreeMap<String, BTreeSet<usize>>,
    /// The claims by which a rule gives each: none for what is stated.
    by: BTreeMap<String, BTreeSet<String>>,
    /// How many steps from what is stated each was found: none for what is stated.
    steps: BTreeMap<String, usize>,
    /// The places that say nothing but what is certain: they are of no group.
    facts: BTreeSet<usize>,
    /// The names each place writes, and the way it would give each.
    names: Vec<Vec<String>>,
    ways: Vec<Vec<(String, Option<bool>)>>,
    group: BTreeMap<String, usize>,
}

/// What a call reads of a host: the places, and the claims that are certain and read with
/// what they follow from. A rule read for one claim may name others that it gives as well:
/// nothing is read for them.
#[cfg(feature = "harness")]
struct Taken {
    places: BTreeSet<usize>,
    certain: BTreeSet<String>,
}

#[cfg(feature = "harness")]
impl Sure {
    /// Step by step, so that what gives a claim is one thing: at each step the firm rules
    /// that name a claim found at the step before are read in the order of the request,
    /// under what was found before that step, and a rule left with one claim to settle
    /// settles it, the first to do so being the one that gives it.
    fn of(request: &Value, certainty: Certainty) -> Sure {
        // A graph's edges are followed to what does not hold, and no further.
        let falls_only = certainty == Certainty::Falls;
        let asks = firm_clauses(request);
        let names = written(request);
        assert_eq!(asks.len(), names.len());
        let known = request["known"].as_array().map_or(0, Vec::len);
        let mut stated: BTreeMap<String, BTreeSet<bool>> = BTreeMap::new();
        let mut on: BTreeMap<String, BTreeSet<usize>> = BTreeMap::new();
        for (place, ask) in asks.iter().enumerate().take(known) {
            for (name, holds) in ask.iter().flatten().flatten() {
                stated.entry(name.clone()).or_default().insert(*holds);
                on.entry(name.clone()).or_default().insert(place);
            }
        }
        // Stated both ways, a claim is the same in no scenario: there is none.
        let both: BTreeSet<String> = stated
            .iter()
            .filter(|(_, ways)| ways.len() == 2)
            .map(|(name, _)| name.clone())
            .collect();
        on.retain(|name, _| !both.contains(name));
        let mut is: BTreeMap<String, bool> = stated
            .iter()
            .filter(|(name, _)| !both.contains(*name))
            .map(|(name, ways)| (name.clone(), ways.contains(&true)))
            .collect();
        let mut by: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        let mut steps: BTreeMap<String, usize> = is.keys().map(|n| (n.clone(), 0)).collect();
        let mut last: BTreeSet<String> = is.keys().cloned().collect();
        for step in 1.. {
            let mut found: BTreeSet<String> = BTreeSet::new();
            for (place, ask) in asks.iter().enumerate().skip(known) {
                let clauses = ask.iter().flatten();
                if !clauses
                    .clone()
                    .flatten()
                    .any(|(name, _)| last.contains(name))
                {
                    continue;
                }
                let before = |name: &String| match steps.get(name) {
                    Some(&at) if at < step => Some(is[name]),
                    _ => None,
                };
                // An edge asks one thing: a rule that asks several is not followed there.
                if falls_only && clauses.clone().count() > 1 {
                    continue;
                }
                // What the rule gives, each claim by the first of its clauses to give it.
                let mut gives: Vec<(String, bool, BTreeSet<String>)> = vec![];
                for clause in clauses.clone() {
                    let mut left = clause.iter().filter(|(name, _)| before(name).is_none());
                    let (Some((claim, wanted)), None) = (left.next(), left.next()) else {
                        continue;
                    };
                    let met = clause.iter().any(|(name, way)| before(name) == Some(*way));
                    let left_open = is.contains_key(claim) || both.contains(claim);
                    if met || left_open || (falls_only && *wanted) {
                        continue;
                    }
                    if !gives.iter().any(|(name, _, _)| name == claim) {
                        let others = clause.iter().map(|(name, _)| name).filter(|n| *n != claim);
                        gives.push((claim.clone(), *wanted, others.cloned().collect()));
                    }
                }
                // One that would then be broken, by what is certain or by what it asks
                // itself, gives nothing.
                let mut then = is.clone();
                then.extend(gives.iter().map(|(name, way, _)| (name.clone(), *way)));
                let broken = |clause: &BTreeSet<(String, bool)>| {
                    let against = |(name, way): &(String, bool)| then.get(name) == Some(&!way);
                    clause.iter().all(against)
                };
                if clauses.clone().any(broken) {
                    continue;
                }
                for (claim, wanted, others) in gives {
                    let mut rests = BTreeSet::from([place]);
                    rests.extend(others.iter().flat_map(|other| on[other].iter().copied()));
                    is.insert(claim.clone(), wanted);
                    steps.insert(claim.clone(), step);
                    on.insert(claim.clone(), rests);
                    by.insert(claim.clone(), others);
                    found.insert(claim);
                }
            }
            if found.is_empty() {
                break;
            }
            last = found;
        }
        // What says nothing but what is certain: every claim it names is, and they are
        // as it asks.
        let so = |(name, wanted): &(String, bool)| is.get(name) == Some(wanted);
        let facts = (0..asks.len())
            .filter(|&place| {
                asks[place].as_ref().is_some_and(|clauses| {
                    names[place].iter().all(|name| is.contains_key(name))
                        && clauses.iter().all(|clause| clause.iter().any(so))
                })
            })
            .collect();
        let mut sure = Sure {
            is,
            on,
            by,
            steps,
            facts,
            names,
            ways: ways(request),
            group: BTreeMap::new(),
        };
        sure.group = sure.groups();
        sure
    }

    /// The name by which a statement or a rule is of its group: the first that is not
    /// certain, and the first of all when every one is. None for what says nothing but
    /// what is certain.
    fn owner(&self, place: usize) -> Option<&String> {
        if self.facts.contains(&place) {
            return None;
        }
        let names = &self.names[place];
        let free = names.iter().find(|name| !self.is.contains_key(*name));
        free.or(names.first())
    }

    /// The group a statement or a rule is of.
    fn of_group(&self, place: usize) -> Option<usize> {
        self.owner(place).map(|name| self.group[name])
    }

    /// The groups of names a request links: names that one statement or rule holds
    /// together. What is certain links nothing: such claims are linked only by what
    /// names nothing else and does not go without saying.
    fn groups(&self) -> BTreeMap<String, usize> {
        let mut group: BTreeMap<String, usize> = BTreeMap::new();
        for (place, names) in self.names.iter().enumerate() {
            for name in names {
                let fresh = group.len();
                group.entry(name.clone()).or_insert(fresh);
            }
            let Some(into) = self.owner(place).map(|n| group[n]) else {
                continue;
            };
            let apart = names.iter().any(|name| !self.is.contains_key(name));
            for name in names {
                if apart && self.is.contains_key(name) {
                    continue;
                }
                let from = group[name];
                for g in group.values_mut().filter(|g| **g == from) {
                    *g = into;
                }
            }
        }
        group
    }

    /// The groups a call reaches: the group of each name it writes, but for a claim that
    /// is certain. Asked why of, such a claim brings its own group and that of every
    /// statement and rule that names it; and, when it is stated, that of every one that
    /// names a claim it gives by itself. Only written, it brings none.
    fn reached_by(&self, named: &BTreeSet<String>, asked: &BTreeSet<String>) -> BTreeSet<usize> {
        let sure = |name: &&String| self.is.contains_key(*name);
        let mut reached: BTreeSet<usize> = named
            .iter()
            .filter(|name| !sure(name))
            .filter_map(|name| self.group.get(name).copied())
            .collect();
        for claim in asked.iter().filter(sure) {
            reached.insert(self.group[claim]);
            let gives = self.by.iter().filter(|(_, by)| by.contains(claim));
            let gives = gives
                .filter(|_| self.steps[claim] == 0)
                .map(|(name, _)| name);
            let bears: BTreeSet<&String> = gives.chain([claim]).collect();
            for (place, names) in self.names.iter().enumerate() {
                if names.iter().any(|name| bears.contains(name)) {
                    reached.extend(self.of_group(place));
                }
            }
        }
        reached
    }

    /// Whether a place could give a claim that is certain as it is.
    fn could(&self, place: usize, claim: &String) -> bool {
        let mut ways = self.ways[place].iter().filter(|(name, _)| name == claim);
        ways.any(|(_, way)| way.is_none_or(|holds| holds == self.is[claim]))
    }

    /// What is read of the host for these groups and for a call: their statements and
    /// rules, what the certain claims they name follow from, and those the call writes;
    /// and, for one it asks about, whatever could give it.
    fn taken(
        &self,
        keep: &dyn Fn(usize) -> bool,
        named: &BTreeSet<String>,
        asked: &BTreeSet<String>,
    ) -> Taken {
        let all = 0..self.names.len();
        let of_them = |place: &usize| self.of_group(*place).is_some_and(keep);
        let mut places: BTreeSet<usize> = all.clone().filter(of_them).collect();
        for claim in asked.iter().filter(|name| self.is.contains_key(*name)) {
            let gives = |place: &usize| self.facts.contains(place) && self.could(*place, claim);
            places.extend(all.clone().filter(gives));
        }
        let written = places.iter().flat_map(|&place| &self.names[place]);
        let cited = written
            .chain(named)
            .filter(|name| self.is.contains_key(*name));
        let mut certain: BTreeSet<String> = cited.cloned().collect();
        places.extend(
            certain
                .iter()
                .flat_map(|name| self.on[name].iter().copied()),
        );
        // And the claims by which rules give those, all the way back.
        loop {
            let by = certain.iter().filter_map(|name| self.by.get(name));
            let more: BTreeSet<String> = by.flatten().cloned().collect();
            let before = certain.len();
            certain.extend(more);
            if certain.len() == before {
                break;
            }
        }
        Taken { places, certain }
    }

    /// Among the claims that are certain and read, those that something which is not read
    /// could give as they are. Whether such a claim can do without what it follows from is
    /// then not known.
    fn beyond(&self, taken: &Taken) -> BTreeSet<String> {
        let elsewhere = |claim: &&String| {
            let unread = (0..self.names.len()).filter(|place| !taken.places.contains(place));
            { unread }.any(|place| self.could(place, claim))
        };
        taken.certain.iter().filter(elsewhere).cloned().collect()
    }

    /// These places of a request as a request of its own, with every choice of the groups
    /// kept.
    fn cut_of(&self, request: &Value, taken: &Taken, keep: &dyn Fn(usize) -> bool) -> Value {
        let mut place = 0;
        let mut take = |key: &str| -> Vec<Value> {
            let mut out = vec![];
            for entry in request[key].as_array().cloned().unwrap_or_default() {
                if taken.places.contains(&place) {
                    out.push(entry);
                }
                place += 1;
            }
            out
        };
        let (known, assumed, rules) = (take("known"), take("assumed"), take("rules"));
        let choices: serde_json::Map<String, Value> = request["choices"]
            .as_object()
            .cloned()
            .unwrap_or_default()
            .into_iter()
            .filter(|(name, _)| self.group.get(name).is_some_and(|&g| keep(g)))
            .collect();
        json!({"choices": choices, "known": known, "assumed": assumed, "rules": rules})
    }
}

/// A part of a host's request as a theory of its own, its claims in the order the host
/// holds them, whichever of its statements names them first: what follows is listed in
/// that order, on the part as on the whole host.
#[cfg(feature = "harness")]
fn in_the_order_of(claims: &[String], request: &Value) -> Theory {
    let names: BTreeSet<String> = written(request).into_iter().flatten().collect();
    let choices = request["choices"].as_object();
    let mut theory = Theory::new();
    for name in claims.iter().filter(|name| names.contains(*name)) {
        if !choices.is_some_and(|choices| choices.contains_key(name)) {
            theory.claim(name).expect("a claim of the host");
        }
    }
    theory.extend(request).expect("a cut reads");
    theory
}

/// An answer in which the grounds at these places are not said to be needed: what a part
/// says in place of "needed" of what a claim follows from, when more is said of that
/// claim than the part reads.
#[cfg(feature = "harness")]
fn not_said_needed(value: &Value, unexamined: &BTreeSet<u64>) -> Value {
    match value {
        Value::Array(values) => values
            .iter()
            .map(|v| not_said_needed(v, unexamined))
            .collect(),
        Value::Object(fields) => {
            let mut out: serde_json::Map<String, Value> = fields
                .iter()
                .map(|(key, value)| (key.clone(), not_said_needed(value, unexamined)))
                .collect();
            let at = fields.get("id").and_then(Value::as_u64);
            let cut_at = fields.get("origin") == Some(&json!("host"))
                && at.is_some_and(|id| unexamined.contains(&id));
            if cut_at && fields.get("needed") == Some(&json!(true)) {
                out.insert("needed".into(), Value::Null);
                out.insert("needed_elsewhere".into(), json!("unexamined"));
            }
            out.into()
        }
        other => other.clone(),
    }
}

/// The same in the text of an answer: `unexamined` gives each such ground as the answer
/// writes it, with whether it is the statement that holds as known a claim of which more
/// is said, or something such a claim follows from.
#[cfg(feature = "harness")]
fn not_written_needed(text: &str, unexamined: &BTreeMap<String, bool>) -> String {
    const NEEDED: &str = " — needed: without it, this no longer holds";
    const KNOWN: &str =
        " — held as known: whether the rest of the host gives it as well was not looked into";
    const GIVES: &str = " — gives a claim held for certain: whether the rest of the host gives \
                         that claim as well was not looked into";
    let lines = text.lines().map(|line| {
        let ground = line.strip_suffix(NEEDED).and_then(|before| {
            let said = unexamined.get(before.strip_prefix("- ")?)?;
            Some((before, said))
        });
        match ground {
            Some((before, true)) => format!("{before}{KNOWN}"),
            Some((before, false)) => format!("{before}{GIVES}"),
            None => line.to_string(),
        }
    });
    lines.collect::<Vec<_>>().join("\n")
}

/// A bound call is answered on the parts of the host its names reach, as if they were the
/// whole host. Over hosts made of groups of claims that rules link, sometimes across two
/// groups, this test reads by itself which names the host links to the call's, and from
/// that alone checks the answer twice.
///
/// Against the call over a host cut down to those groups by the test: the same answer, but
/// for the rank of a rule and the place of a statement, which are the whole host's; each
/// place is checked against the whole host's theory, and so is the count of other groups
/// that do not hold together. A host that hands those groups over itself, from the names
/// the tool gives it, gets the same answer again.
///
/// And, when the whole host holds together, against the call over the whole host: same
/// status, same conflict down to the place of each statement, same repairs in the same
/// order, same reasons; what follows is the whole host's list cut down to the linked names.
/// A call the tool refuses is refused in the same words.
#[cfg(feature = "harness")]
#[test]
fn a_bound_call_read_on_its_parts_is_the_call_on_the_whole_host() {
    let seen = bound_calls_read_on_parts(Certainty::Given, false);
    let [
        read,
        scoped,
        torn,
        whole_too,
        conflicts,
        across,
        placed,
        refusals,
    ] = seen[..8]
    else {
        panic!("{seen:?}")
    };
    let [
        not_said,
        not_said_whole,
        same_text,
        only_cited,
        cut_at,
        given,
        followed,
        _,
    ] = seen[8..]
    else {
        panic!("{seen:?}")
    };
    assert!(
        read > 3_000 && scoped > 2_000 && torn > 300 && whole_too > 800 && conflicts > 150,
        "{seen:?}"
    );
    assert!(across > 200 && placed > 1_000 && refusals > 300, "{seen:?}");
    assert!(
        not_said > 15 && not_said_whole > 10 && same_text > 1_000 && only_cited > 100,
        "{seen:?}"
    );
    assert!(cut_at > 300 && given > 30 && followed > 150, "{seen:?}");
}

/// The same when the host is cut as a store read by its edges is ([`graph::theory_around`]):
/// at what it states as known, and at the claims that firm rules then say do not hold. One
/// that they say holds links like any other.
#[cfg(feature = "harness")]
#[test]
fn a_bound_call_read_on_parts_cut_as_a_graph_is_the_call_on_the_whole_host() {
    let seen = bound_calls_read_on_parts(Certainty::Falls, false);
    let [
        read,
        scoped,
        torn,
        whole_too,
        conflicts,
        across,
        placed,
        refusals,
    ] = seen[..8]
    else {
        panic!("{seen:?}")
    };
    let [
        not_said,
        not_said_whole,
        same_text,
        only_cited,
        cut_at,
        given,
        followed,
        _,
    ] = seen[8..]
    else {
        panic!("{seen:?}")
    };
    assert!(
        read > 3_000 && scoped > 2_000 && torn > 300 && whole_too > 800 && conflicts > 150,
        "{seen:?}"
    );
    assert!(across > 200 && placed > 1_000 && refusals > 300, "{seen:?}");
    assert!(
        not_said > 10 && not_said_whole > 5 && same_text > 1_000 && only_cited > 100,
        "{seen:?}"
    );
    assert!(cut_at > 300 && given > 10 && followed > 50, "{seen:?}");
}

/// The same over hosts where much follows from what is held as known: rules that name the
/// claims many groups rest on, and more of them, so that most calls are read with a claim
/// that rules give, some of them steps away.
#[cfg(feature = "harness")]
#[test]
fn a_bound_call_read_with_what_rules_give_is_the_call_on_the_whole_host() {
    let seen = bound_calls_read_on_parts(Certainty::Given, true);
    let [read, scoped, torn, whole_too, conflicts] = seen[..5] else {
        panic!("{seen:?}")
    };
    let [not_said, not_said_whole, _, _, cut_at, given, followed, far] = seen[8..] else {
        panic!("{seen:?}")
    };
    assert!(
        read > 3_000 && scoped > 2_000 && torn > 300 && whole_too > 300 && conflicts > 50,
        "{seen:?}"
    );
    assert!(not_said > 15 && not_said_whole > 10, "{seen:?}");
    assert!(
        cut_at > 300 && given > 150 && followed > 500 && far > 50,
        "{seen:?}"
    );
}

/// The calls of the tests above, over hosts cut at what is certain by this; `dense` for
/// hosts where much follows from what is stated. What was met, counted.
#[cfg(feature = "harness")]
fn bound_calls_read_on_parts(certainty: Certainty, dense: bool) -> Vec<usize> {
    // How often a literal is of a claim no group owns, and how many rules a group has.
    let (hub_in, rules_most, seed) = match dense {
        true => (3, 6, 0x0000_d0c5_ed00_ca12),
        false => (9, 4, 0x0000_f0c0_5ed0_ca11),
    };
    let bound = |host: &Theory| match certainty == Certainty::Given {
        false => ResolveTool::over(host.clone()).cut_as_read_by_edges(),
        true => ResolveTool::over(host.clone()),
    };
    let mut rng = Rng(seed);
    let (mut given, mut followed, mut far) = (0, 0, 0);
    let (mut read, mut scoped, mut conflicts, mut refusals, mut across) = (0, 0, 0, 0, 0);
    let (mut torn, mut whole_too, mut placed) = (0, 0, 0);
    let (mut not_said, mut other_ground, mut other_conflict) = (0, 0, 0);
    let (mut not_said_whole, mut same_text, mut only_cited, mut cut_at) = (0, 0, 0, 0);
    use crate::cdcl_open::{Budget, Options, Witness, solve};
    let ample = Budget {
        conflicts: 1_000_000,
        decisions: 50_000_000,
        propagations: 2_000_000_000,
        steps: 20_000_000_000,
    };
    let has_model =
        |vars: usize, clauses: &[Vec<i32>]| match solve(vars, clauses, ample, Options::default())
            .expect("it loads")
            .witness
        {
            Witness::Model(_) => true,
            Witness::Refuted { .. } => false,
            Witness::Unknown => panic!("a handful of statements, undecided"),
        };
    for case in 0..4_000 {
        let groups = 2 + rng.below(5) as usize;
        let size = 2 + rng.below(4);
        let chosen: Vec<bool> = (0..groups).map(|_| rng.below(3) == 0).collect();
        let lit = |rng: &mut Rng, g: usize| -> String {
            let sign = if rng.flip() { "" } else { "!" };
            if chosen[g] && rng.below(4) == 0 {
                format!("{sign}g{g}k={}", ["a", "b", "c"][rng.below(3) as usize])
            } else if rng.below(hub_in) == 0 {
                // A claim of no group, that any may name: held as known below, it links
                // none of them; left alone or held both ways, it makes one part of them.
                format!("{sign}h{}", rng.below(2))
            } else {
                format!("{sign}g{g}c{}", rng.below(size))
            }
        };
        let rule = |rng: &mut Rng, a: usize, b: usize| -> Value {
            match rng.below(7) {
                0 => json!({"if": [lit(rng, a)], "then": [lit(rng, b)]}),
                1 => json!({"never": [lit(rng, a), lit(rng, b)]}),
                2 => json!({"if": [lit(rng, a)], "then_any": [lit(rng, b), lit(rng, a)]}),
                3 => json!({"at_most": 1, "of": [lit(rng, a), lit(rng, b), lit(rng, a)]}),
                // Rules that give several claims at once: read for one, they name the others.
                4 => json!({"if": [lit(rng, a)], "then": [lit(rng, b), lit(rng, a)]}),
                5 => json!({"if": [lit(rng, a), lit(rng, b)], "then": [lit(rng, b), lit(rng, a)]}),
                _ => json!({"any": [lit(rng, a), lit(rng, b)]}),
            }
        };
        let some = |rng: &mut Rng, most: u64, of: &[usize]| -> Vec<String> {
            (0..rng.below(most + 1))
                .map(|_| {
                    let g = of[rng.below(of.len() as u64) as usize];
                    lit(rng, g)
                })
                .collect()
        };
        let trusted = |rng: &mut Rng, lits: Vec<String>| -> Vec<Value> {
            lits.into_iter()
                .map(|l| json!({"claim": l, "trust": 1 + rng.below(5)}))
                .collect()
        };
        let every: Vec<usize> = (0..groups).collect();
        let mut rules = vec![];
        for g in 0..groups {
            for _ in 0..rng.below(rules_most) {
                rules.push(rule(&mut rng, g, g));
            }
        }
        if rng.below(5) == 0 {
            let (a, b) = (rng.below(groups as u64), rng.below(groups as u64));
            rules.push(rule(&mut rng, a as usize, b as usize));
        }
        let choices: serde_json::Map<String, Value> = (0..groups)
            .filter(|&g| chosen[g])
            .map(|g| (format!("g{g}k"), json!(["a", "b", "c"])))
            .collect();
        let mut known = some(&mut rng, groups as u64 / 2, &every);
        for hub in ["h0", "h1"] {
            match rng.below(6) {
                0 | 1 => known.push(hub.to_string()),
                2 => known.push(format!("!{hub}")),
                3 => known.extend([hub.to_string(), format!("!{hub}")]),
                _ => {}
            }
        }
        let held = some(&mut rng, groups as u64, &every);
        let host_request = json!({
            "choices": choices,
            "known": known,
            "assumed": trusted(&mut rng, held),
            "rules": rules,
        });
        let Ok((host, _)) = Theory::parse(&host_request) else {
            continue;
        };

        // The call names one or two groups, and now and then a claim of its own.
        let reach: Vec<usize> = (0..1 + rng.below(2))
            .map(|_| rng.below(groups as u64) as usize)
            .collect();
        let mut said = some(&mut rng, 1, &reach);
        if rng.below(6) == 0 {
            said.push(format!("new{case}"));
        }
        let held = some(&mut rng, 2, &reach);
        let mut call = json!({
            "known": said,
            "assumed": trusted(&mut rng, held),
            "rules": (0..rng.below(2))
                .map(|_| {
                    let (a, b) = (rng.below(reach.len() as u64), rng.below(reach.len() as u64));
                    rule(&mut rng, reach[a as usize], reach[b as usize])
                })
                .collect::<Vec<_>>(),
            "what_if": some(&mut rng, 1, &reach),
            "why": some(&mut rng, 2, &reach),
            "repairs": 1 + rng.below(3),
        });
        // Now and then a call the tool refuses, in ways that name the host.
        match rng.below(16) {
            0 => call["known"] = json!([format!("g{}k=z", reach[0])]),
            1 => call["choices"] = json!({format!("g{}c0", reach[0]): ["x", "y"]}),
            2 => call["choices"] = json!({format!("g{}k", reach[0]): ["x", "y"]}),
            3 => call["oops"] = json!(1),
            _ => {}
        }

        // What the host links, read here: what it holds for certain, which links nothing,
        // then the names that one statement or rule of the host holds together, and the
        // groups those links make.
        let sure = std::rc::Rc::new(Sure::of(&host_request, certainty));
        // A host that hands its parts over itself, from the names the tool gives it.
        let handing = {
            let (request, sure) = (host_request.clone(), sure.clone());
            let order = host.claims.clone();
            ResolveTool::over_reach_for(move |names, asked| {
                let reached = sure.reached_by(names, asked);
                let keep = |g| reached.contains(&g);
                let taken = sure.taken(&keep, names, asked);
                let mut theory = in_the_order_of(&order, &sure.cut_of(&request, &taken, &keep));
                // What it cut at: the claims held for certain of which the host says more.
                for name in sure.beyond(&taken) {
                    let claim = theory.claim(&name).expect("a claim of the cut");
                    theory.named_elsewhere(claim).expect("its own claim");
                }
                Ok(theory)
            })
        };
        let shown = || format!("case {case}\nhost {host_request}\ncall {call}");
        let whole = ResolveTool::over(host.clone()).whole().run(&call);
        let parts = bound(&host).run(&call);
        read += 1;
        assert_eq!(
            (parts.refused, parts.failed),
            (whole.refused, whole.failed),
            "{}",
            shown()
        );
        let (Some(w), Some(p)) = (
            whole.structured.as_ref().and_then(Value::as_object),
            parts.structured.as_ref().and_then(Value::as_object),
        ) else {
            assert_eq!(parts.text, whole.text, "{}", shown());
            assert_eq!(parts.structured, whole.structured, "{}", shown());
            // Handed the names of the call, the host hands over what makes it refused too.
            let handed = handing.run(&call);
            assert!(
                handed.invalid_arguments == whole.invalid_arguments,
                "{}",
                shown()
            );
            assert!(handed.structured.is_none(), "{}", shown());
            refusals += 1;
            continue;
        };
        if !p.contains_key("scope") {
            // The call reaches every statement and rule of the host: the same answer, to
            // the letter.
            assert_eq!(parts.text, whole.text, "{}", shown());
            assert_eq!(parts.structured, whole.structured, "{}", shown());
            continue;
        }
        scoped += 1;
        let status = |host: &Theory| {
            let alone = ResolveTool::over(host.clone()).whole().run(&json!({}));
            alone.structured.expect("an answer")["status"].clone()
        };
        let sound = status(&host) == "consistent";

        let named: BTreeSet<String> = written(&call).into_iter().flatten().collect();
        let why = call["why"].as_array().cloned().unwrap_or_default();
        let asked: BTreeSet<String> = why.iter().filter_map(|l| l.as_str().map(about)).collect();
        let reached = sure.reached_by(&named, &asked);
        let certain = |name: &String| sure.is.contains_key(name);
        if named
            .iter()
            .any(|name| certain(name) && !asked.contains(name))
        {
            only_cited += 1;
        }
        // What the groups reached name that the host holds for certain comes with them,
        // and so does what the call cites.
        let within = |g: usize| reached.contains(&g);
        let taken = sure.taken(&within, &named, &asked);
        // What an answer on them speaks of: the claims of those groups, those of no group,
        // and the certain ones that what is read gives. A claim that a rule read for
        // another names, and that nothing read gives, is named and nothing more.
        let linked = |literal: &str| {
            let name = about(literal);
            match certain(&name) {
                true => sure.on[&name].is_subset(&taken.places),
                false => sure.group.get(&name).is_none_or(|g| reached.contains(g)),
            }
        };
        if reached.len() > 1 {
            across += 1;
        }
        let nothing = BTreeSet::new();
        let cut = |request: &Value, keep: &dyn Fn(usize) -> bool| {
            sure.cut_of(request, &sure.taken(keep, &nothing, &nothing), keep)
        };
        let parse = |request: &Value| in_the_order_of(&host.claims, request);

        // First reading: the call over those parts alone, as a host of their own. Only the
        // rank of a rule and the place of a statement are the whole host's; and so is the
        // wording of a repair, which says whether the host has anything to give up at all.
        let lines = |text: &str| -> Value {
            text.lines()
                .filter(|line| !line.starts_with("SCOPE") && !line.starts_with("REPAIR ORDER"))
                .collect::<Vec<_>>()
                .into()
        };
        let kept: Vec<usize> = taken.places.iter().copied().collect();
        // But for one thing a part cannot say: that a consequence cannot do without what
        // a claim held for certain follows from, when something of the host that the part
        // does not read could give that claim.
        let beyond = sure.beyond(&taken);
        let cited = &taken.certain;
        let part = sure.cut_of(&host_request, &taken, &within);
        let alone = ResolveTool::over(parse(&part)).whole().run(&call);
        // Where those statements and rules stand in the part: its choices come first.
        let ahead = part["choices"].as_object().expect("choices").len();
        let follows_from: BTreeSet<usize> =
            beyond.iter().flat_map(|c| &sure.on[c]).copied().collect();
        let unexamined: BTreeSet<u64> = (0..kept.len())
            .filter(|&at| follows_from.contains(&kept[at]))
            .map(|at| (ahead + at) as u64)
            .collect();
        // And how the answer writes each of them: as the part with the call in it does.
        let spoken = {
            let mut spoken = parse(&part);
            spoken.begin_guarded_call();
            spoken.extend(&call).expect("the part took the call");
            spoken
        };
        let known = host_request["known"].as_array().map_or(0, Vec::len);
        let written_so: BTreeMap<String, bool> = (0..kept.len())
            .filter(|&at| follows_from.contains(&kept[at]))
            .map(|at| {
                // The statement that holds as known a claim of which more is said, or
                // something such a claim follows from.
                let states = kept[at] < known
                    && written(&host_request)[kept[at]]
                        .iter()
                        .all(|name| beyond.contains(name));
                (spoken.describe(ItemId(ahead + at)), states)
            })
            .collect();
        if follows_from.iter().any(|&place| place >= known) {
            given += 1;
        }
        // And the calls read with a claim that rules give, whatever else names it.
        let by_rule = |name: &String| sure.steps[name] > 0;
        if cited.iter().any(by_rule) {
            followed += 1;
        }
        if cited.iter().any(|name| sure.steps[name] > 1) {
            far += 1;
        }
        let alone_json =
            not_said_needed(alone.structured.as_ref().expect("an answer"), &unexamined);
        if &alone_json != alone.structured.as_ref().expect("an answer") {
            not_said += 1;
        }
        // How many such claims the answer says there are: the ones found here.
        let counted = match beyond.len() {
            0 => Value::Null,
            n => json!(n),
        };
        assert_eq!(
            p["scope"]["known_named_elsewhere"],
            counted,
            "{}\nbeyond {beyond:?}\ntaken {part}\ntext {}",
            shown(),
            parts.text
        );
        if !beyond.is_empty() {
            cut_at += 1;
        }
        assert_eq!(
            alike(parts.structured.as_ref().expect("an answer")),
            alike(&alone_json),
            "{}\nthe parts: {part}\nnamed beyond: {beyond:?}",
            shown()
        );
        assert_eq!(
            alike(&lines(&parts.text)),
            alike(&lines(&not_written_needed(&alone.text, &written_so))),
            "{}",
            shown()
        );
        // And the same over the host that hands its parts over itself: what it is given
        // must be enough to find every part.
        let handed = handing.run(&call);
        assert_eq!(
            alike(handed.structured.as_ref().expect("an answer")),
            alike(parts.structured.as_ref().expect("an answer")),
            "{}",
            shown()
        );
        assert_eq!(
            alike(&lines(&handed.text)),
            alike(&lines(&parts.text)),
            "{}",
            shown()
        );
        // Each of the host's statements the answer names is at the place the answer gives.
        fn places(value: &Value, out: &mut Vec<(usize, String)>) {
            match value {
                Value::Array(values) => values.iter().for_each(|v| places(v, out)),
                Value::Object(fields) => {
                    if let (Some(id), Some(text)) = (fields.get("id"), fields.get("text")) {
                        if fields.get("origin") == Some(&json!("host")) {
                            let id = id.as_u64().expect("a place") as usize;
                            out.push((id, text.as_str().expect("words").to_string()));
                        }
                    }
                    fields.values().for_each(|v| places(v, out));
                }
                _ => {}
            }
        }
        let mut named_items = vec![];
        places(
            parts.structured.as_ref().expect("an answer"),
            &mut named_items,
        );
        for (id, text) in named_items {
            // The host's own theory has no call in it, and so no "[host]" to tell apart.
            let words = text.trim_end_matches(" [host]");
            assert_eq!(host.describe(ItemId(id)), words, "{}", shown());
            placed += 1;
        }
        // What the answer says of the rest: how many other groups do not hold together.
        let others: BTreeSet<usize> = sure
            .group
            .values()
            .copied()
            .filter(|g| !reached.contains(g))
            .collect();
        let torn_elsewhere = others
            .iter()
            .filter(|&&g| status(&parse(&cut(&host_request, &|h| h == g))) != "consistent")
            .count();
        assert_eq!(p["scope"]["torn"], json!(torn_elsewhere), "{}", shown());
        let holds_here = status(&parse(&part)) == "consistent";
        assert_eq!(sound, torn_elsewhere == 0 && holds_here, "{}", shown());
        let said_of_rest = if torn_elsewhere == 0 { "holds" } else { "torn" };
        assert_eq!(p["scope"]["rest"], said_of_rest, "{}", shown());
        if torn_elsewhere > 0 {
            torn += 1;
        }
        if !sound {
            // The whole host's answer is about a conflict that may be anywhere in it.
            continue;
        }

        // Second reading, for a host that holds together: the call over the whole host.
        let lists = ["certain", "expected", "after_repair"];
        for (key, value) in w {
            if lists.contains(&key.as_str()) {
                let cut: Vec<&Value> = value
                    .as_array()
                    .expect("a list of literals")
                    .iter()
                    .filter(|l| linked(l.as_str().expect("a literal")))
                    .collect();
                let got: Vec<&Value> = p[key].as_array().expect("a list").iter().collect();
                assert_eq!(got, cut, "{key}\n{}", shown());
            } else if key == "why" || key == "conflict" {
                // Compared below: a part may show another conflict, or other grounds.
            } else if key != "conflicts" {
                // `conflicts` is the work the search took, less on a part than on the whole.
                assert_eq!(p.get(key), Some(value), "{key}\n{}", shown());
            }
        }
        assert_eq!(p.len(), w.len() + 1, "{}", shown());
        // What is shown of a conflict and of each reason. The whole host may explain a
        // claim it holds as known by what else gives it, statements of other parts that
        // the part does not read: the part then shows another conflict, or other grounds,
        // that rest on the statement holding the claim as known. Whatever it shows is
        // checked here on the whole host with the solver alone: it cannot hold together,
        // or it gives the consequence, and no statement of it can be dropped. Where both
        // show the same grounds, "needed" is the same, or not said by the part.
        let full = {
            let mut full = host.clone();
            full.begin_guarded_call();
            full.extend(&call).expect("the whole host took the call");
            full
        };
        let written = engine::Engine::new(&full, Limits::DEFAULT);
        let ids = |items: &Value| -> Vec<usize> {
            let items = items.as_array().expect("a list of statements").iter();
            items
                .map(|i| i["id"].as_u64().expect("a place") as usize)
                .collect()
        };
        let irreducible = |set: &[usize], denied: Option<Lit>| {
            let (vars, clauses) = written.clauses_of(set, denied);
            assert!(!has_model(vars, &clauses), "{set:?} hold\n{}", shown());
            for dropped in set {
                let rest: Vec<usize> = set.iter().copied().filter(|g| g != dropped).collect();
                let (vars, clauses) = written.clauses_of(&rest, denied);
                assert!(
                    has_model(vars, &clauses),
                    "{set:?} without {dropped}\n{}",
                    shown()
                );
            }
        };
        let mut same_shown = true;
        if let Some(conflict) = w.get("conflict") {
            let mine = &p["conflict"];
            for key in ["smallest", "proved", "by"] {
                assert_eq!(mine[key], conflict[key], "{key}\n{}", shown());
            }
            if mine["items"] != conflict["items"] {
                assert_eq!(mine["smallest"], json!(true), "{}", shown());
                irreducible(&ids(&mine["items"]), None);
                other_conflict += 1;
                same_shown = false;
            }
        } else {
            assert!(p.get("conflict").is_none(), "{}", shown());
        }
        let no_reasons = vec![];
        let reasons = |of: &serde_json::Map<String, Value>| -> Vec<Value> {
            of.get("why")
                .and_then(Value::as_array)
                .unwrap_or(&no_reasons)
                .clone()
        };
        let (mine, theirs) = (reasons(p), reasons(w));
        assert_eq!(mine.len(), theirs.len(), "{}", shown());
        for (mine, theirs) in mine.iter().zip(&theirs) {
            for key in ["literal", "verdict", "level", "unmentioned"] {
                assert_eq!(mine[key], theirs[key], "{key}\n{}", shown());
            }
            if ids(&mine["from"]) != ids(&theirs["from"]) {
                assert_eq!(mine["smallest"], json!(true), "{}", shown());
                let asked = full
                    .clone()
                    .lit(mine["literal"].as_str().expect("a literal"));
                let asked = asked.expect("a literal of the host");
                let denied = match mine["verdict"].as_str() {
                    Some("follows") => !asked,
                    Some("ruled_out") => asked,
                    other => panic!("{other:?} with grounds\n{}", shown()),
                };
                irreducible(&ids(&mine["from"]), Some(denied));
                other_ground += 1;
                same_shown = false;
                continue;
            }
            for key in ["smallest", "proved", "by"] {
                assert_eq!(mine[key], theirs[key], "{key}\n{}", shown());
            }
            let grounds = |of: &Value| of["from"].as_array().expect("grounds").clone();
            for (mine, theirs) in grounds(mine).iter().zip(&grounds(theirs)) {
                if mine.get("needed_elsewhere").is_some() {
                    // Needed on the part alone; on the whole host, the rest may give it.
                    assert_eq!(mine["needed"], Value::Null, "{}", shown());
                    assert!(theirs["needed"].is_boolean(), "{}", shown());
                    not_said_whole += 1;
                    same_shown = false;
                } else {
                    assert_eq!(mine, theirs, "{}", shown());
                }
            }
        }
        // The text is the same but for what follows, cut down likewise, and the last line.
        let said = |text: &str| -> Vec<String> {
            text.lines()
                .filter(|line| {
                    !["CERTAIN", "EXPECTED", "AFTER THE REPAIR", "SCOPE"]
                        .iter()
                        .any(|head| line.starts_with(head))
                })
                .map(str::to_string)
                .collect()
        };
        if same_shown {
            assert_eq!(said(&parts.text), said(&whole.text), "{}", shown());
            same_text += 1;
        }
        assert!(
            parts
                .text
                .lines()
                .last()
                .is_some_and(|l| l.starts_with("SCOPE: read "))
        );
        let (kept, all) = (p["scope"]["read"].as_u64(), p["scope"]["of"].as_u64());
        assert!(kept < all, "{}", shown());
        whole_too += 1;
        if w["status"] == "conflict" {
            conflicts += 1;
        }
    }
    println!(
        "{read} calls, {scoped} read on parts ({torn} with the host torn elsewhere, \
         {whole_too} also against the whole host, {conflicts} of them in conflict), \
         {across} across two parts, {placed} places checked, {refusals} refused; \
         {not_said} answers where a part does not say needed what the parts alone would, \
         {not_said_whole} such grounds against the whole host, {other_conflict} other \
         conflicts and {other_ground} other grounds shown than the whole host's, \
         {same_text} texts the same; {only_cited} calls that cite a claim held as known \
         without asking why of it; {cut_at} answers read with a claim held as known that \
         the rest of the host names too, {given} of them with a claim that rules give; \
         {followed} calls read with a claim that rules give, {far} with one that is more \
         than a step away"
    );
    vec![
        read,
        scoped,
        torn,
        whole_too,
        conflicts,
        across,
        placed,
        refusals,
        not_said,
        not_said_whole,
        same_text,
        only_cited,
        cut_at,
        given,
        followed,
        far,
    ]
}

/// What a bound tool reads, and what it says of the rest of the host.
#[cfg(feature = "harness")]
#[test]
fn a_bound_call_says_how_much_of_the_host_it_read() {
    use std::cell::RefCell;
    use std::rc::Rc;
    let scope = |outcome: &this_harness::Outcome| -> Option<Value> {
        let fields = outcome.structured.as_ref().and_then(Value::as_object)?;
        fields.get("scope").cloned()
    };
    let parse = |request: &Value| Theory::parse(request).expect("the host reads").0;
    // Two parts: a door, and a lamp that nothing links to it.
    let world = json!({
        "known": ["key"],
        "assumed": [{"claim": "lamp", "trust": 2}],
        "rules": [{"if": ["key"], "then": ["door"]}, {"if": ["lamp"], "then": ["light"]}],
    });
    let call = json!({"known": ["!door"]});
    let whole = ResolveTool::over(parse(&world)).whole();
    let expected = whole.run(&call);
    assert!(scope(&expected).is_none() && expected.text.contains("light"));

    // A fixed host: its parts, and whether the rest holds, from the first call.
    let fixed = ResolveTool::over(parse(&world));
    let held = json!({"read": 2, "of": 4, "rest": "holds", "torn": 0});
    for _ in 0..3 {
        let answer = fixed.run(&call);
        assert_eq!(scope(&answer), Some(held.clone()), "{}", answer.text);
        assert!(!answer.text.contains("light"), "{}", answer.text);
        let last = answer.text.lines().last().expect("a last line");
        assert!(last.starts_with("SCOPE: read 2 of the host's 4 statements and rules"));
        assert!(
            last.contains("The rest holds together on its own"),
            "{last}"
        );
    }
    // Asked to, it reads the whole host; a clone keeps what was asked.
    assert_eq!(fixed.clone().whole().run(&call).text, expected.text);
    assert_eq!(scope(&fixed.clone().run(&call)), Some(held.clone()));

    // A live host is read on its parts at once, but the rest is looked into only the second
    // time the same theory comes: a host that is another one at every call pays nothing
    // for it.
    let now = Rc::new(RefCell::new(world.clone()));
    let live = {
        let now = now.clone();
        ResolveTool::over_live(move || Theory::parse(&now.borrow()).expect("it reads").0)
    };
    let unseen = json!({"read": 2, "of": 4, "rest": "unexamined", "torn": null});
    let first = live.run(&call);
    assert_eq!(scope(&first), Some(unseen), "{}", first.text);
    assert!(first.text.contains("was not looked into"), "{}", first.text);
    assert_eq!(scope(&live.run(&call)), Some(held.clone()));
    assert_eq!(scope(&live.run(&call)), Some(held));
    // The host moves: the answer is of the host as it is now.
    now.borrow_mut()["rules"] = json!([
        {"if": ["key"], "then": ["door"]},
        {"if": ["lamp"], "then": ["light"]},
        {"if": ["door"], "then": ["draught"], "trust": 3},
    ]);
    // Its rest was looked into, so it is followed: the part that came is read, the lamp's
    // is what it was found to be. (A firm rule from the door would be one more thing that
    // is certain, and no part at all.)
    let read = || super::tool::PARTS_READ.with(|read| read.get());
    let before = read();
    let moved = live.run(&call);
    assert_eq!(scope(&moved).expect("a scope")["rest"], "holds");
    assert_eq!(read() - before, 1);
    // The call states something of the door, which is certain: it is read with what the
    // door follows from, not with what else names it. A call about the draught reads that.
    assert!(!moved.text.contains("draught"), "{}", moved.text);
    let draught = live.run(&json!({"why": ["draught"]}));
    assert!(
        draught.text.contains("WHY draught: FOLLOWS"),
        "{}",
        draught.text
    );
    assert_eq!(scope(&live.run(&call)).expect("a scope")["rest"], "holds");
    assert_eq!(read() - before, 1);

    // A host torn elsewhere: the call is answered on what it names, as over the host that
    // holds, and told that another part does not hold together.
    let mut torn_world = world.clone();
    torn_world["known"] = json!(["key", "!light"]);
    let torn = ResolveTool::over(parse(&torn_world));
    let answer = torn.run(&call);
    let said = json!({"read": 2, "of": 5, "rest": "torn", "torn": 1});
    assert_eq!(scope(&answer), Some(said), "{}", answer.text);
    let but_last = |text: &str| {
        text.lines()
            .rev()
            .skip(1)
            .map(str::to_string)
            .collect::<Vec<_>>()
    };
    assert_eq!(but_last(&answer.text), but_last(&fixed.run(&call).text));
    assert!(
        answer
            .text
            .contains("Elsewhere, 1 of the host's parts do not hold together"),
        "{}",
        answer.text
    );
    // The call that names the torn part is shown its conflict, and is told nothing is
    // torn elsewhere.
    let lamp = torn.run(&json!({"why": ["light"]}));
    assert!(
        lamp.text.starts_with("CONFLICT") && lamp.text.contains("lamp"),
        "{}",
        lamp.text
    );
    assert_eq!(scope(&lamp).expect("a scope")["rest"], "holds");
    // Read whole, the same call is about the lamp, which it did not name.
    let read_whole = torn.clone().whole().run(&call);
    assert!(scope(&read_whole).is_none() && read_whole.text.contains("lamp"));

    // A value of one of the host's choices names that choice, and reaches its part.
    let moody = ResolveTool::over(parse(&json!({
        "choices": {"mood": ["calm", "angry"]},
        "known": ["key"],
        "rules": [{"if": ["mood=angry"], "then": ["shouts"]}, {"if": ["key"], "then": ["door"]}],
    })));
    let answer = moody.run(&json!({"what_if": ["!mood=calm"]}));
    assert_eq!(
        scope(&answer).expect("a scope")["read"],
        2,
        "{}",
        answer.text
    );
    assert!(
        answer.text.contains("shouts") && !answer.text.contains("door"),
        "{}",
        answer.text
    );

    // A host that hands its parts over itself is given the names of the call, a choice by
    // its name. Labels and choice values do not pull in unrelated claims.
    let asked: Rc<RefCell<Vec<String>>> = Rc::default();
    let handing = {
        let (asked, world) = (asked.clone(), world.clone());
        ResolveTool::over_reach(move |names| {
            asked.borrow_mut().extend(names.iter().cloned());
            let mut door = world.clone();
            door["assumed"] = json!([{"claim": "key", "trust": 2}]);
            door["rules"] = json!([{"if": ["key"], "then": ["door"]}]);
            Ok(Theory::parse(&door).map_err(|e| format!("door: {e}"))?.0)
        })
    };
    let answer = handing.run(&json!({
        "known": ["!door"],
        "what_if": ["mood=calm"],
        "choices": {"weather": ["dry", "wet"]},
        "rules": [{"if": ["door"], "then": ["!draught"], "name": "a label"}],
    }));
    assert_eq!(&*asked.borrow(), &["door", "draught", "mood", "weather"]);
    // "mood" is no choice of what was handed over: refused, as on any host.
    assert!(
        answer.invalid_arguments && scope(&answer).is_none(),
        "{}",
        answer.text
    );
    let answer = handing.run(&call);
    // Three statements and rules over two claims.
    let handed = json!({"read": 3, "of": null, "rest": "unexamined", "torn": null});
    assert_eq!(scope(&answer), Some(handed), "{}", answer.text);
    assert!(answer.text.starts_with("CONFLICT") && answer.text.contains("[host]"));
    assert!(
        answer
            .text
            .ends_with("The rest of the host was not looked into."),
        "{}",
        answer.text
    );

    // A host that cannot be read says so, and the call fails with its words.
    let down = ResolveTool::over_reach(|_| Err("the store is closed".into()));
    let answer = down.run(&call);
    assert!(answer.failed.is_some() && answer.structured.is_none());
    assert!(
        answer.text.contains("the store is closed"),
        "{}",
        answer.text
    );

    // A call that names nothing of the host is read on nothing of it; one that names every
    // part is the call on the whole host, to the letter.
    let apart = fixed.run(&json!({"known": ["rain"], "assumed": [{"claim": "!rain", "trust": 1}]}));
    assert!(
        apart.text.contains("SCOPE: read 0 of the host's 4"),
        "{}",
        apart.text
    );
    let every = json!({"known": ["!door", "!light"]});
    assert_eq!(fixed.run(&every).text, whole.run(&every).text);
    assert_eq!(fixed.run(&every).structured, whole.run(&every).structured);
}

/// A store of claims for the tests: nodes with a name, some of which stand for no claim,
/// and edges.
#[cfg(feature = "harness")]
#[derive(Clone)]
struct Toy {
    nodes: Vec<Option<(String, graph::Standing)>>,
    names: Vec<String>,
    edges: Vec<(usize, usize, graph::Link)>,
    /// The store can tell how many edges reach a node without reading them.
    counts: bool,
    /// The store finds the edges that exclude a node without reading the others.
    tells: bool,
    /// The nodes whose edges were read, each time they were, either way.
    read: std::rc::Rc<std::cell::RefCell<Vec<usize>>>,
    /// The nodes whose claim was read, each time it was.
    claimed: std::rc::Rc<std::cell::RefCell<Vec<usize>>>,
    /// The nodes the edges that reach were asked of, in order: all of them, or only those
    /// that exclude, whether the store could tell or not.
    reaching: std::rc::Rc<std::cell::RefCell<Vec<(usize, bool)>>>,
}

#[cfg(feature = "harness")]
impl graph::Graph for Toy {
    type Node = usize;
    fn named(&self, name: &str) -> Vec<usize> {
        (0..self.names.len())
            .filter(|&i| self.names[i] == name)
            .collect()
    }
    fn claim(&self, node: usize) -> Option<(String, graph::Standing)> {
        self.claimed.borrow_mut().push(node);
        self.nodes[node].clone()
    }
    fn links_from(&self, node: usize) -> Vec<(usize, graph::Link)> {
        self.read.borrow_mut().push(node);
        let out = self.edges.iter().filter(|e| e.0 == node);
        out.map(|&(_, to, link)| (to, link)).collect()
    }
    fn links_to(&self, node: usize) -> Vec<(usize, graph::Link)> {
        self.read.borrow_mut().push(node);
        self.reaching.borrow_mut().push((node, true));
        let back = self.edges.iter().filter(|e| e.1 == node);
        back.map(|&(from, _, link)| (from, link)).collect()
    }
    fn in_degree(&self, node: usize) -> Option<usize> {
        let reaching = self.edges.iter().filter(|e| e.1 == node);
        self.counts.then_some(reaching.count())
    }
    fn excluding(&self, node: usize) -> Option<Vec<usize>> {
        let reaching = self.edges.iter().filter(|e| e.1 == node);
        let reaching = reaching.filter(|e| e.2 == graph::Link::Excludes);
        self.reaching.borrow_mut().push((node, false));
        self.tells.then(|| reaching.map(|e| e.0).collect())
    }
}

#[cfg(feature = "harness")]
impl Toy {
    /// The names of the claims that do not hold because of what is held as known, read here
    /// by the test itself: each with how many steps away from it.
    fn falls(&self) -> BTreeMap<String, usize> {
        let known = |name: &String| {
            let standing = self
                .nodes
                .iter()
                .flatten()
                .find(|(n, standing)| n == name && *standing == graph::Standing::Known);
            standing.is_some()
        };
        let edges: Vec<(&String, &String, graph::Link)> = { self.edges.iter() }
            .filter_map(|&(a, b, link)| {
                let (a, b) = (self.nodes[a].as_ref()?, self.nodes[b].as_ref()?);
                (a.0 != b.0).then_some((&a.0, &b.0, link))
            })
            .collect();
        let mut falls: BTreeMap<String, usize> = BTreeMap::new();
        for step in 1.. {
            let mut found: BTreeSet<&String> = BTreeSet::new();
            for &(a, b, link) in &edges {
                match link {
                    graph::Link::Excludes if step == 1 && known(a) => found.insert(b),
                    graph::Link::Excludes if step == 1 && known(b) => found.insert(a),
                    graph::Link::Requires if falls.contains_key(b) => found.insert(a),
                    _ => false,
                };
            }
            found.retain(|name| !known(name) && !falls.contains_key(*name));
            if found.is_empty() {
                break;
            }
            falls.extend(found.into_iter().map(|name| (name.clone(), step)));
        }
        falls
    }
}

/// What a store was asked of the edges that reach each node: those that exclude at most once,
/// and never once all of them were read.
#[cfg(feature = "harness")]
fn asked_once(log: &[(usize, bool)], shown: &str) {
    let mut seen: BTreeMap<usize, (bool, bool)> = BTreeMap::new();
    for &(node, all) in log {
        let (read_all, alone) = seen.entry(node).or_default();
        match all {
            true => *read_all = true,
            false => {
                assert!(!*read_all && !*alone, "asked again of {node}\n{shown}");
                *alone = true;
            }
        }
    }
}

/// A graph that hands over the part a call reaches by following its own edges, against the
/// same graph read whole and cut by the tool. Clusters of nodes, edges inside a cluster and
/// now and then across two, a name borne by two nodes of different clusters, nodes that
/// stand for no claim and link nothing though edges pass through them. Same answers, and
/// the graph read only the nodes of the clusters reached.
#[cfg(feature = "harness")]
#[test]
fn a_graph_hands_over_the_part_its_names_reach() {
    use graph::{Graph, Link, Standing};
    let mut rng = Rng(0x0000_6eaf_0ed6_e5ca);
    let (mut calls, mut fewer, mut twins, mut conflicts, mut cut_at) = (0, 0, 0, 0, 0);
    let mut nodes_read = 0;
    let (mut asked_falls, mut with_falls, mut far) = (0, 0, 0);
    for case in 0..3_000 {
        // One graph in two is made for claims to fall, some of them far from what is known:
        // larger clusters, where most edges say what a claim needs.
        let steep = case % 2 == 1;
        let clusters = 2 + rng.below(5) as usize;
        let size = 2 + rng.below(3) as usize + if steep { 3 } else { 0 };
        let mut toy = Toy {
            nodes: vec![],
            names: vec![],
            edges: vec![],
            counts: true,
            tells: false,
            read: Default::default(),
            claimed: Default::default(),
            reaching: Default::default(),
        };
        for c in 0..clusters {
            for i in 0..size {
                let standing = match rng.below(5) {
                    0 => Standing::Known,
                    t => Standing::Assumed(t as u32),
                };
                let name = format!("n{c}x{i}");
                // One node in ten stands for no claim.
                toy.nodes
                    .push((rng.below(10) != 0).then(|| (name.clone(), standing)));
                toy.names.push(name);
            }
        }
        // A second node for a name of another cluster: the two clusters are one part.
        if rng.below(4) == 0 {
            let twin = rng.below((clusters * size) as u64) as usize;
            if let Some((name, _)) = toy.nodes[twin].clone() {
                toy.nodes.push(Some((name.clone(), Standing::Assumed(2))));
                toy.names.push(name);
                let other = rng.below((clusters * size) as u64) as usize;
                toy.edges.push((toy.nodes.len() - 1, other, Link::Requires));
                twins += 1;
            }
        }
        let link = |rng: &mut Rng| match rng.below(if steep { 7 } else { 3 }) {
            0 | 3.. => Link::Requires,
            1 => Link::Excludes,
            _ => Link::Supports(1 + rng.below(3) as u32),
        };
        for c in 0..clusters {
            for _ in 0..rng.below(2 * size as u64) {
                let (a, b) = (
                    rng.below(size as u64) as usize,
                    rng.below(size as u64) as usize,
                );
                toy.edges.push((c * size + a, c * size + b, link(&mut rng)));
            }
        }
        if rng.below(5) == 0 {
            let all = (clusters * size) as u64;
            let edge = (
                rng.below(all) as usize,
                rng.below(all) as usize,
                link(&mut rng),
            );
            toy.edges.push(edge);
        }
        let Ok(whole) = graph::theory_of(&toy, 0..toy.nodes.len()) else {
            continue;
        };
        // One statement for each node that stands for a claim, and at most a rule an edge.
        let stand = toy.nodes.iter().flatten().count();
        assert!((stand..=stand + toy.edges.len()).contains(&whole.size()));
        // Cut as the graph is read: at what it states as known, and at what does not hold
        // because of that.
        let cut_by_the_tool = ResolveTool::over(whole).cut_as_read_by_edges();
        let handing = ResolveTool::over_graph(toy.clone());
        let falls = toy.falls();
        // The same store when it cannot count its edges, and when it then finds alone those
        // that exclude a node.
        let mut mute = toy.clone();
        mute.counts = false;
        let mut telling = mute.clone();
        telling.tells = true;
        // What that store is asked: for each node, the edges that exclude it at most once,
        // and never once all those that reach it were read.
        telling.reaching = Default::default();
        let asked_of = telling.reaching.clone();
        let [mute, telling] = [mute, telling].map(ResolveTool::over_graph);
        for _ in 0..3 {
            let name = |rng: &mut Rng| {
                let sign = if rng.flip() { "" } else { "!" };
                let node = rng.below(toy.names.len() as u64) as usize;
                format!("{sign}{}", toy.names[node])
            };
            let why = match falls
                .keys()
                .nth(rng.below(1 + 2 * falls.len() as u64) as usize)
            {
                Some(fallen) => format!("!{fallen}"),
                None => name(&mut rng),
            };
            let call = json!({
                "known": (0..rng.below(2)).map(|_| name(&mut rng)).collect::<Vec<_>>(),
                "assumed": [{"claim": name(&mut rng), "trust": 1 + rng.below(5)}],
                "why": [why],
                "repairs": 1 + rng.below(3),
            });
            let expected = cut_by_the_tool.run(&call);
            let shown = || format!("case {case}\ncall {call}");
            // A call reads what each node stands for once, and its edges once each way:
            // what it is answered on is what its reach was decided on.
            toy.read.borrow_mut().clear();
            toy.claimed.borrow_mut().clear();
            toy.reaching.borrow_mut().clear();
            let handed = handing.run(&call);
            asked_once(&toy.reaching.borrow(), &shown());
            for (log, most) in [(&toy.claimed, 1), (&toy.read, 2)] {
                let mut times: BTreeMap<usize, usize> = BTreeMap::new();
                for &node in log.borrow().iter() {
                    *times.entry(node).or_default() += 1;
                }
                let again = times.iter().find(|&(_, &read)| read > most);
                assert_eq!(again, None, "read more than {most} times\n{}", shown());
                nodes_read += times.len();
            }
            // The tool that cut the whole theory knows the host can give something up
            // elsewhere, and says in which order; a part handed over does not say it.
            let lines = |text: &str| -> Value {
                let kept = text
                    .lines()
                    .filter(|line| !line.starts_with("SCOPE") && !line.starts_with("REPAIR ORDER"));
                kept.collect::<Vec<_>>().into()
            };
            assert_eq!(
                alike(&lines(&handed.text)),
                alike(&lines(&expected.text)),
                "{}",
                shown()
            );
            assert_eq!(
                alike(handed.structured.as_ref().expect("an answer")),
                alike(expected.structured.as_ref().expect("an answer")),
                "{}",
                shown()
            );
            // A store that says less reads more, and is answered the same but for what is
            // said of facts that are only cited: that nothing was looked into.
            asked_of.borrow_mut().clear();
            let (mute, telling) = (mute.run(&call), telling.run(&call));
            asked_once(&asked_of.borrow(), &shown());
            assert_eq!(mute.text, telling.text, "{}", shown());
            assert_eq!(mute.structured, telling.structured, "{}", shown());
            let status = |outcome: &this_harness::Outcome| {
                let found = outcome.structured.as_ref().expect("an answer");
                let scope = found["scope"]["read"].clone();
                (found["status"].clone(), found["repairs"].clone(), scope)
            };
            assert_eq!(status(&mute), status(&handed), "{}", shown());
            // What the graph read: the nodes its names reach, counted here from the theory
            // the tool cut, and no more.
            let names = mentioned(&call);
            let reached = graph::reached(&toy, &names);
            assert!(reached.iter().all(|&n| toy.claim(n).is_some()));
            let why = mentioned(&json!({"why": call["why"]}));
            asked_falls += why.iter().filter(|name| falls.contains_key(*name)).count();
            let steps = reached.iter().filter_map(|&n| falls.get(&toy.names[n]));
            let steps = steps.max().copied().unwrap_or(0);
            with_falls += usize::from(steps > 0);
            far += usize::from(steps > 1);
            let read = handed.structured.as_ref().expect("an answer")["scope"]["read"].clone();
            let cut = expected.structured.as_ref().expect("an answer")["scope"]["read"].clone();
            if !cut.is_null() {
                assert_eq!(read, cut, "{}", shown());
                fewer += 1;
            }
            // And the same claims held as known are said to be named elsewhere: none when
            // the tool that cut the theory read all of it.
            let elsewhere = |outcome: &this_harness::Outcome| {
                outcome.structured.as_ref().expect("an answer")["scope"]["known_named_elsewhere"]
                    .clone()
            };
            assert_eq!(elsewhere(&handed), elsewhere(&expected), "{}", shown());
            if !elsewhere(&handed).is_null() {
                cut_at += 1;
            }
            calls += 1;
            if expected.text.starts_with("CONFLICT") {
                conflicts += 1;
            }
        }
    }
    println!(
        "{calls} calls, {fewer} on fewer statements than the graph holds, {twins} graphs with a name borne twice, {conflicts} in conflict, {cut_at} read with a claim that is certain and that the rest of the graph could give, {asked_falls} that ask about a claim that falls, {with_falls} that reach one, {far} one that is steps away from what is known"
    );
    assert!(cut_at > 300, "{cut_at}");
    assert!(
        asked_falls > 500 && with_falls > 1_000 && far > 300,
        "{asked_falls} {with_falls} {far}"
    );
    assert!(
        calls > 3_000 && fewer > 2_000 && twins > 200 && conflicts > 500 && nodes_read > 20_000,
        "{calls} {fewer} {twins} {conflicts} {nodes_read}"
    );
}

fn junk(rng: &mut Rng) -> Value {
    match rng.below(22) {
        0 => Value::Null,
        1 => json!(true),
        2 => json!(-1),
        3 => json!(0),
        4 => json!(1),
        5 => json!(u64::MAX),
        6 => json!(1.5),
        7 => json!(1e300),
        8 => json!(""),
        9 => json!("c0"),
        10 => json!("!c0"),
        11 => json!("!!c0"),
        12 => json!("k0=v0"),
        13 => json!("k0="),
        14 => json!("=v0"),
        15 => json!("n".repeat(100)),
        16 => json!("tab\there"),
        17 => json!([]),
        18 => json!([[]]),
        19 => json!({}),
        20 => json!({"claim": "c0", "trust": 1001}),
        _ => json!(["c0", "c0", "!c0"]),
    }
}

const FIELDS: [&str; 21] = [
    "choices",
    "known",
    "assumed",
    "rules",
    "what_if",
    "why",
    "repairs",
    "consequences",
    "name",
    "values",
    "claim",
    "trust",
    "if",
    "then",
    "then_any",
    "never",
    "any",
    "at_most",
    "at_least",
    "exactly",
    "of",
];

/// One change somewhere in a request: a value replaced, a field removed, renamed or added,
/// an element repeated.
fn mangle(rng: &mut Rng, v: &mut Value) {
    let descend = rng.below(4) != 0;
    match v {
        Value::Object(map) if descend && !map.is_empty() => {
            let key = map
                .keys()
                .nth(rng.below(map.len() as u64) as usize)
                .cloned();
            let key = key.expect("the map has that many keys");
            match rng.below(6) {
                0 => {
                    map.remove(&key);
                }
                1 => {
                    let held = map.remove(&key).expect("the key was just read");
                    map.insert(FIELDS[rng.below(21) as usize].to_string(), held);
                }
                2 => {
                    map.insert(FIELDS[rng.below(21) as usize].to_string(), junk(rng));
                }
                _ => mangle(rng, map.get_mut(&key).expect("the key was just read")),
            }
        }
        Value::Array(items) if descend && !items.is_empty() => {
            let at = rng.below(items.len() as u64) as usize;
            match rng.below(5) {
                0 => {
                    items.remove(at);
                }
                1 => {
                    let again = items[at].clone();
                    items.push(again);
                }
                2 => items.push(junk(rng)),
                _ => mangle(rng, &mut items[at]),
            }
        }
        _ => *v = junk(rng),
    }
}

/// Whatever a model writes, the answer is an answer or a sentence saying what to change:
/// never a fall. A request is taken well formed and damaged once or twice, then read by
/// the free tool and on top of a host; what is accepted is answered and written out both ways.
#[test]
fn no_request_makes_the_tool_fall_over() {
    let mut rng = Rng(0x5eed_0bad_f00d);
    let (mut read, mut turned_away) = (0, 0);
    for round in 0..20_000 {
        let mut request = random_request(&mut rng);
        for _ in 0..1 + rng.below(2) {
            mangle(&mut rng, &mut request);
        }
        let guarded = round % 2 == 1;
        let outcome = std::panic::catch_unwind(|| {
            let mut theory = if guarded { host() } else { Theory::new() };
            if guarded {
                theory.begin_guarded_call();
            }
            match theory.extend(&request) {
                Err(why) => {
                    assert!(!why.is_empty());
                    false
                }
                Ok(query) => {
                    let answer = theory.resolve(&query, Limits::QUICK);
                    assert!(!answer.text(&theory).is_empty());
                    assert!(answer.json(&theory)["status"].is_string());
                    true
                }
            }
        });
        match outcome {
            Ok(true) => read += 1,
            Ok(false) => turned_away += 1,
            Err(_) => panic!("fell over on {request}"),
        }
    }
    // Both sides are exercised: a damaged request is often still a request.
    assert!(
        read > 1_000 && turned_away > 1_000,
        "{read} read, {turned_away} turned away"
    );
}

/// A theory too large for the engine to call small, torn in places: three hundred claims
/// and more.
fn large_torn_request(rng: &mut Rng) -> Value {
    let groups = 160 + rng.below(60);
    torn_request(rng, groups)
}

/// Groups of claims with rules inside each, a few known, a few assumed, and questions on
/// what is known: each group may be torn on its own, apart from the others.
fn torn_request(rng: &mut Rng, groups: u64) -> Value {
    let size = 4 + rng.below(3);
    let lit = |rng: &mut Rng, g: u64| {
        let sign = if rng.flip() { "" } else { "!" };
        format!("{sign}g{g}c{}", rng.below(size))
    };
    let mut rules = vec![];
    let (mut known, mut assumed) = (vec![], vec![]);
    let mut asked: Vec<String> = vec![];
    for g in 0..groups {
        for _ in 0..rng.below(5) {
            rules.push(match rng.below(4) {
                0 => json!({"if": [lit(rng, g)], "then": [lit(rng, g)]}),
                1 => json!({"never": [lit(rng, g), lit(rng, g)]}),
                2 => json!({"any": [lit(rng, g), lit(rng, g)], "trust": 3}),
                _ => json!({"if": [lit(rng, g), lit(rng, g)], "then": [lit(rng, g)]}),
            });
        }
        if rng.below(6) == 0 {
            known.push(lit(rng, g));
            // What else of this group follows from it, or is ruled out by it?
            if asked.len() < 8 {
                asked.push(lit(rng, g));
            }
        }
        for _ in 0..rng.below(3) {
            assumed.push(json!({"claim": lit(rng, g), "trust": 1 + rng.below(5)}));
        }
    }
    json!({
        "known": known, "assumed": assumed, "rules": rules, "repairs": 1, "why": asked,
    })
}

/// In a theory too large for a trial to be cheap, a conflict is reduced on a solver of its
/// own, which holds the statements of the conflict and nothing else. What it is reduced to
/// is checked here by another search, on the clauses of those statements as the theory
/// writes them: together they have no model, and without any one of them they have one.
#[test]
fn a_conflict_reduced_apart_is_one_and_needs_each_of_its_statements() {
    use crate::cdcl_open::{Budget, Options, Witness, solve};
    let ample = Budget {
        conflicts: 1_000_000,
        decisions: 50_000_000,
        propagations: 2_000_000_000,
        steps: 20_000_000_000,
    };
    let has_model =
        |vars: usize, clauses: &[Vec<i32>]| match solve(vars, clauses, ample, Options::default())
            .expect("it loads")
            .witness
        {
            Witness::Model(_) => true,
            Witness::Refuted { .. } => false,
            Witness::Unknown => panic!("a handful of statements, undecided"),
        };
    let mut rng = Rng(0x00c0_7f11_c7a9_a27e);
    let (mut reduced, mut statements, mut longest) = (0, 0, 0);
    let (mut padded, mut dropped_in_all, mut reasons, mut grounds, mut spared) = (0, 0, 0, 0, 0);
    for case in 0..120 {
        let request = large_torn_request(&mut rng);
        let Ok((theory, query)) = Theory::parse(&request) else {
            continue;
        };
        assert!(
            theory.claims.len() > 256,
            "case {case}: {} claims",
            theory.claims.len()
        );
        let answer = engine::Engine::new(&theory, Limits::DEFAULT).answer(&query);
        let Some(conflict) = answer.conflict() else {
            continue;
        };
        assert!(conflict.smallest && conflict.proof.is_some(), "case {case}");
        let set: Vec<usize> = conflict.items.iter().map(|item| item.index()).collect();
        let written = engine::Engine::new(&theory, Limits::DEFAULT);
        let (vars, clauses) = written.clauses_of(&set, None);
        assert!(
            !has_model(vars, &clauses),
            "case {case}: {set:?} hold together"
        );
        for dropped in &set {
            let rest: Vec<usize> = set.iter().copied().filter(|g| g != dropped).collect();
            let (vars, clauses) = written.clauses_of(&rest, None);
            assert!(
                has_model(vars, &clauses),
                "case {case}: {set:?} is a conflict without {dropped}"
            );
        }
        reduced += 1;
        statements += set.len();
        longest = longest.max(set.len());

        // The same conflict buried among statements it does not need, of the whole theory:
        // reduced again, it is a conflict none of whose statements can be dropped.
        let mut buried = set.clone();
        for _ in 0..12 {
            buried.push(rng.below(theory.items.len() as u64) as usize);
        }
        buried.sort_unstable();
        buried.dedup();
        let mut engine = engine::Engine::new(&theory, Limits::DEFAULT);
        let (again, smallest) = engine.reduce(buried.clone(), None);
        assert!(smallest, "case {case}");
        assert!(again.iter().all(|g| buried.contains(g)), "case {case}");
        let (vars, clauses) = written.clauses_of(&again, None);
        assert!(
            !has_model(vars, &clauses),
            "case {case}: {again:?} hold together"
        );
        for dropped in &again {
            let rest: Vec<usize> = again.iter().copied().filter(|g| g != dropped).collect();
            let (vars, clauses) = written.clauses_of(&rest, None);
            assert!(
                has_model(vars, &clauses),
                "case {case}: {again:?} without {dropped}"
            );
        }
        padded += 1;
        dropped_in_all += buried.len() - again.len();

        // A reason is reduced the same way, against the opposite of what it explains: what
        // it rests on cannot hold with that opposite, and each of its grounds is needed.
        for reason in answer.reasons() {
            let against = match reason.verdict {
                Verdict::Follows => !reason.lit,
                Verdict::RuledOut => reason.lit,
                _ => continue,
            };
            let from: Vec<usize> = reason.from.iter().map(|g| g.item.index()).collect();
            let (vars, clauses) = written.clauses_of(&from, Some(against));
            assert!(
                !has_model(vars, &clauses),
                "case {case}: a reason that proves nothing"
            );
            if reason.smallest {
                for dropped in &from {
                    let rest: Vec<usize> = from.iter().copied().filter(|g| g != dropped).collect();
                    let (vars, clauses) = written.clauses_of(&rest, Some(against));
                    assert!(
                        has_model(vars, &clauses),
                        "case {case}: a ground not needed"
                    );
                }
            }
            reasons += 1;
            grounds += from.len();

            // And buried the same way: what is left still proves it, with nothing to spare.
            let mut buried = from.clone();
            for _ in 0..12 {
                buried.push(rng.below(theory.items.len() as u64) as usize);
            }
            buried.sort_unstable();
            buried.dedup();
            let mut engine = engine::Engine::new(&theory, Limits::DEFAULT);
            let (again, smallest) = engine.reduce(buried.clone(), Some(against));
            assert!(smallest, "case {case}");
            assert!(again.iter().all(|g| buried.contains(g)), "case {case}");
            let (vars, clauses) = written.clauses_of(&again, Some(against));
            assert!(
                !has_model(vars, &clauses),
                "case {case}: {again:?} prove nothing"
            );
            for dropped in &again {
                let rest: Vec<usize> = again.iter().copied().filter(|g| g != dropped).collect();
                let (vars, clauses) = written.clauses_of(&rest, Some(against));
                assert!(
                    has_model(vars, &clauses),
                    "case {case}: {again:?} without {dropped}"
                );
            }
            spared += buried.len() - again.len();
        }
    }
    println!(
        "{reduced} conflicts reduced, {statements} statements in all, the longest of {longest}; \
         {padded} buried among others, {dropped_in_all} statements dropped; {reasons} reasons \
         resting on {grounds} statements, {spared} dropped once buried"
    );
    assert!(reduced > 60 && longest >= 4, "{reduced} {longest}");
    assert!(
        padded > 60
            && dropped_in_all > 500
            && reasons > 100
            && grounds > reasons + 30
            && spared > 1000,
        "{padded} {dropped_in_all} {reasons} {grounds} {spared}"
    );
}

/// Short of work, the reduction apart says less and never something false: on the same
/// large theories under limits drawn at random, a conflict is one, a conflict called the
/// smallest needs each of its statements, and a reason proves what it explains, all by a
/// search that shares nothing with the engine.
#[test]
fn a_reduction_cut_short_says_less_and_nothing_false() {
    use crate::cdcl_open::{Budget, Options, Witness, solve};
    let ample = Budget {
        conflicts: 1_000_000,
        decisions: 50_000_000,
        propagations: 2_000_000_000,
        steps: 20_000_000_000,
    };
    let has_model =
        |vars: usize, clauses: &[Vec<i32>]| match solve(vars, clauses, ample, Options::default())
            .expect("it loads")
            .witness
        {
            Witness::Model(_) => true,
            Witness::Refuted { .. } => false,
            Witness::Unknown => panic!("a handful of statements, undecided"),
        };
    let mut rng = Rng(0x5eed_0f57_a12e_d000);
    let (mut conflicts, mut smallest, mut cut, mut unproved, mut open) = (0, 0, 0, 0, 0);
    let (mut reasons, mut reasons_cut, mut unsettled) = (0, 0, 0);
    let (mut finished, mut stopped, mut left_over) = (0, 0, 0usize);
    let mut request = Value::Null;
    for case in 0..600 {
        // Each theory under twelve limits: eight that climb in steps alone, so that one of
        // them stops the reduction midway, then four drawn at random in every count.
        if case % 12 == 0 {
            request = large_torn_request(&mut rng);
        }
        let Ok((theory, query)) = Theory::parse(&request) else {
            continue;
        };
        let rung = case % 12;
        let limits = if rung < 8 {
            let mut limits = Limits::DEFAULT;
            limits.search.steps = (3_000 + rng.below(1_000)) << rung;
            limits
        } else {
            let scale = 1u64 << rng.below(11);
            Limits {
                search: Budget {
                    conflicts: 1 + rng.below(8) * scale,
                    decisions: 50 + rng.below(400) * scale,
                    propagations: 200 + rng.below(2_000) * scale,
                    steps: 2_000 + rng.below(20_000) * scale,
                },
                checks: rng.below(2_000) * scale,
            }
        };
        let answer = engine::Engine::new(&theory, limits).answer(&query);
        let written = engine::Engine::new(&theory, Limits::DEFAULT);
        if answer.status == Status::Open {
            open += 1;
        }
        // The reduction alone, stopped at every stage: a conflict buried among statements
        // it does not need, reduced with a handful of steps to spend.
        let whole =
            (rung == 0).then(|| engine::Engine::new(&theory, Limits::DEFAULT).answer(&query));
        if let Some(conflict) = whole.as_ref().and_then(Answer::conflict) {
            let mut buried: Vec<usize> = conflict.items.iter().map(|item| item.index()).collect();
            for _ in 0..12 {
                buried.push(rng.below(theory.items.len() as u64) as usize);
            }
            buried.sort_unstable();
            buried.dedup();
            for _ in 0..8 {
                let mut short = Limits::DEFAULT;
                let most = 1 << (4 + rng.below(8));
                short.search.steps = 8 + rng.below(most);
                let mut engine = engine::Engine::new(&theory, short);
                let (kept, all_needed) = engine.reduce(buried.clone(), None);
                assert!(kept.iter().all(|g| buried.contains(g)), "case {case}");
                let (vars, clauses) = written.clauses_of(&kept, None);
                assert!(
                    !has_model(vars, &clauses),
                    "case {case}: {kept:?} hold together"
                );
                if all_needed {
                    for dropped in &kept {
                        let rest: Vec<usize> =
                            kept.iter().copied().filter(|g| g != dropped).collect();
                        let (vars, clauses) = written.clauses_of(&rest, None);
                        assert!(
                            has_model(vars, &clauses),
                            "case {case}: {kept:?} called the smallest with {dropped} to spare"
                        );
                    }
                    finished += 1;
                } else {
                    stopped += 1;
                    left_over += kept.len();
                }
            }
        }
        if let Some(conflict) = answer.conflict() {
            let set: Vec<usize> = conflict.items.iter().map(|item| item.index()).collect();
            let (vars, clauses) = written.clauses_of(&set, None);
            assert!(
                !has_model(vars, &clauses),
                "case {case}: {set:?} hold together"
            );
            assert!(
                !conflict.smallest || conflict.proof.is_some(),
                "case {case}"
            );
            conflicts += 1;
            unproved += usize::from(conflict.proof.is_none());
            if conflict.smallest {
                for dropped in &set {
                    let rest: Vec<usize> = set.iter().copied().filter(|g| g != dropped).collect();
                    let (vars, clauses) = written.clauses_of(&rest, None);
                    assert!(
                        has_model(vars, &clauses),
                        "case {case}: {set:?} without {dropped}"
                    );
                }
                smallest += 1;
            } else {
                cut += 1;
            }
        }
        for reason in answer.reasons() {
            let against = match reason.verdict {
                Verdict::Follows => !reason.lit,
                Verdict::RuledOut => reason.lit,
                Verdict::Unsettled => {
                    unsettled += 1;
                    continue;
                }
                Verdict::Open => continue,
            };
            let from: Vec<usize> = reason.from.iter().map(|g| g.item.index()).collect();
            let (vars, clauses) = written.clauses_of(&from, Some(against));
            assert!(
                !has_model(vars, &clauses),
                "case {case}: a reason that proves nothing"
            );
            reasons += 1;
            if reason.smallest {
                for dropped in &from {
                    let rest: Vec<usize> = from.iter().copied().filter(|g| g != dropped).collect();
                    let (vars, clauses) = written.clauses_of(&rest, Some(against));
                    assert!(
                        has_model(vars, &clauses),
                        "case {case}: a ground not needed"
                    );
                }
            } else {
                reasons_cut += 1;
            }
        }
    }
    println!(
        "{conflicts} conflicts under short limits: {smallest} the smallest, {cut} not reduced \
         to the end, {unproved} unproved; {open} answers left open; {reasons} reasons, \
         {reasons_cut} not reduced to the end, {unsettled} unsettled; the reduction alone, \
         {finished} finished and {stopped} stopped midway with {left_over} statements left"
    );
    assert!(conflicts > 400 && cut >= 8 && reasons_cut > 20 && open > 25);
    assert!(finished > 80 && stopped > 150 && left_over > 4 * stopped);
}

/// A trial the limits do not settle leaves its statement in, and the result is then not
/// called the smallest. Only the last trial can be left so with room for the ones before
/// it, so a conflict is given one statement it does not need, stated before the others
/// and therefore tried last, and reduced under every number of steps from 1 to 400.
#[test]
fn a_trial_left_unsettled_is_not_called_needed() {
    use crate::cdcl_open::{Budget, Options, Witness, solve};
    let ample = Budget {
        conflicts: 1_000_000,
        decisions: 50_000_000,
        propagations: 2_000_000_000,
        steps: 20_000_000_000,
    };
    let has_model =
        |vars: usize, clauses: &[Vec<i32>]| match solve(vars, clauses, ample, Options::default())
            .expect("it loads")
            .witness
        {
            Witness::Model(_) => true,
            Witness::Refuted { .. } => false,
            Witness::Unknown => panic!("a handful of statements, undecided"),
        };
    let mut rng = Rng(0x1a57_7214_1000_0001);
    let (mut theories, mut finished, mut stopped) = (0, 0, 0);
    while theories < 12 {
        let request = large_torn_request(&mut rng);
        let (theory, query) = Theory::parse(&request).expect("it reads");
        let answer = engine::Engine::new(&theory, Limits::DEFAULT).answer(&query);
        let Some(conflict) = answer.conflict() else {
            continue;
        };
        let mut set: Vec<usize> = conflict.items.iter().map(|item| item.index()).collect();
        // A statement before all of them, which the conflict does not need.
        let Some(spare) = (0..set[0]).next_back() else {
            continue;
        };
        set.insert(0, spare);
        let written = engine::Engine::new(&theory, Limits::DEFAULT);
        theories += 1;
        for steps in 1..=400 {
            let mut short = Limits::DEFAULT;
            short.search.steps = steps;
            let (kept, all_needed) = engine::Engine::new(&theory, short).reduce(set.clone(), None);
            let (vars, clauses) = written.clauses_of(&kept, None);
            assert!(
                !has_model(vars, &clauses),
                "{steps} steps: {kept:?} hold together"
            );
            if all_needed {
                assert!(
                    !kept.contains(&spare),
                    "{steps} steps: {spare} called needed"
                );
                finished += 1;
            } else {
                stopped += 1;
            }
        }
    }
    println!(
        "{theories} conflicts with a statement to spare: {finished} reductions finished, {stopped} stopped"
    );
    assert!(finished > 400 && stopped > 200);
}

/// `conflicts` pairs of assumptions that exclude each other, apart from one another, each
/// member with a trust of its own; one pair in five is a triple of which two must go.
fn conflicts_apart(conflicts: usize) -> (Theory, u64) {
    let mut t = Theory::new();
    let mut least = 0u64;
    for i in 0..conflicts {
        let trusts = [
            1 + (i % 4) as u32,
            1 + (i / 4 % 5) as u32,
            2 + (i % 3) as u32,
        ];
        let members = if i % 5 == 4 { 3 } else { 2 };
        let lits: Vec<Lit> = (0..members)
            .map(|m| t.claim(&format!("c{i}m{m}")).unwrap())
            .collect();
        for (m, &lit) in lits.iter().enumerate() {
            t.assume(lit, trusts[m]).unwrap();
        }
        // No two of them together: all but the dearest go.
        for a in 0..members {
            for b in a + 1..members {
                t.rule(Rule::never([lits[a], lits[b]])).unwrap();
            }
        }
        let mut given: Vec<u64> = trusts[..members].iter().map(|&t| u64::from(t)).collect();
        given.sort_unstable();
        least += given[..members - 1].iter().sum::<u64>();
    }
    (t, least)
}

/// Conflicts apart from one another are all repaired, by the cheapest way out of each, and
/// that is proved the cheapest. The hunt for it used to try every way out of the one with
/// every way out of the others: thirty conflicts ran a call out of its limits with no repair
/// at all. Three hundred now fit in a hundredth of those limits.
#[test]
fn conflicts_apart_are_repaired_together() {
    let ask = |repairs: usize| Query {
        why: vec![],
        repairs,
        consequences: true,
    };
    // With what follows listed to the end, then the repairs alone in a hundredth of the
    // limits, then four times as many.
    for (conflicts, limits, listed) in [
        (30, Limits::QUICK, true),
        (300, Limits::QUICK, false),
        (1_200, Limits::DEFAULT, true),
    ] {
        let (theory, least) = conflicts_apart(conflicts);
        let answer = theory.resolve(&ask(3), limits);
        assert_eq!(answer.status(), Status::Conflict, "{conflicts}");
        assert_eq!(answer.repairs().len(), 3, "{conflicts}");
        assert!(answer.cheapest_proved(), "{conflicts}");
        if listed {
            assert_eq!(answer.unexamined(), 0, "{conflicts}");
        }
        let costs: Vec<u64> = answer.repairs().iter().map(|r| r.cost).collect();
        assert_eq!(costs[0], least, "{conflicts}");
        assert!(costs.windows(2).all(|w| w[0] <= w[1]), "{costs:?}");
        // Each leaves one member of every conflict standing, and no two are one repair.
        let mut seen: Vec<BTreeSet<usize>> = vec![];
        for repair in answer.repairs() {
            let given: BTreeSet<usize> = repair.give_up.iter().map(|item| item.index()).collect();
            let assumed = theory
                .items
                .iter()
                .enumerate()
                .filter(|(g, item)| item.trust.is_some() && !given.contains(g))
                .count();
            assert_eq!(assumed, conflicts, "{conflicts}");
            assert!(!seen.contains(&given), "{conflicts}");
            seen.push(given);
        }
    }
}

/// A claim refuted by what is observed, and `dependents` claims that rest on it, directly or
/// through one another, each assumed with a trust of its own. With `cut`, one link in ten
/// can be given up instead of the claim it ties, at a price of its own: the claim then
/// stays, and so may those that rest on it.
fn refuted_with_dependents(dependents: usize, cut: bool) -> Theory {
    let mut t = Theory::new();
    let seen = t.claim("observed").unwrap();
    t.known(seen).unwrap();
    let root = t.claim("root").unwrap();
    t.assume(root, 4).unwrap();
    t.rule(Rule::never([seen, root])).unwrap();
    let mut claims = vec![root];
    for i in 0..dependents {
        let claim = t.claim(&format!("d{i}")).unwrap();
        t.assume(claim, 1 + (i % 5) as u32).unwrap();
        // On the root, or on one of those before it.
        let on = claims[if i % 3 == 0 { 0 } else { i / 2 }];
        let link = Rule::when([claim]).then([on]);
        t.rule(if cut && i % 10 == 7 {
            link.trusted(2)
        } else {
            link
        })
        .unwrap();
        claims.push(claim);
    }
    t
}

/// A claim that others rest on, once refuted, takes them with it: every assumption what is
/// known rules out goes in every repair, and one pass finds them all. Found one by one,
/// two thousand of them were two thousand rounds, of which a call has five hundred; found
/// a search each, they do not fit in a hundredth of the limits of a call.
#[test]
fn a_refuted_claim_takes_those_that_rest_on_it() {
    let dependents = 2_000usize;
    let ask = |repairs: usize| Query {
        why: vec![],
        repairs,
        consequences: false,
    };
    // Tied firmly, all of them go, the root first: there is no other way out, and that is
    // proved in a hundredth of the limits of a call.
    let t = refuted_with_dependents(dependents, false);
    let answer = t.resolve(&ask(2), Limits::QUICK);
    assert_eq!(answer.status(), Status::Conflict);
    assert!(answer.cheapest_proved() && answer.no_other_repair());
    assert_eq!(answer.repairs().len(), 1);
    assert_eq!(answer.repairs()[0].give_up.len(), dependents + 1);
    let all: u64 = t
        .items
        .iter()
        .filter_map(|item| item.trust)
        .map(u64::from)
        .sum();
    assert_eq!(answer.repairs()[0].cost, all);

    // Where a tie can be cut, the cheaper of the two goes, and what rests on a claim that
    // stays may stay with it.
    let t = refuted_with_dependents(dependents, true);
    let answer = t.resolve(&ask(1), Limits::DEFAULT);
    assert_eq!(answer.status(), Status::Conflict);
    assert!(answer.cheapest_proved());
    let repair = &answer.repairs()[0];
    let given: BTreeSet<usize> = repair.give_up.iter().map(|item| item.index()).collect();
    let cost: u64 = given
        .iter()
        .map(|&g| u64::from(t.items[g].trust.unwrap()))
        .sum();
    assert_eq!(cost, repair.cost);
    assert!(
        repair.cost < all && given.len() > dependents / 2,
        "{}",
        given.len()
    );
    // What is left holds together: another search, on the theory without what was given up.
    let mut left = Theory::new();
    let again: Vec<Lit> = t.claims.iter().map(|c| left.claim(c).unwrap()).collect();
    let moved = |lit: Lit| {
        let Atom::Claim(c) = lit.atom else {
            unreachable!()
        };
        if lit.holds {
            again[c as usize]
        } else {
            !again[c as usize]
        }
    };
    for (g, item) in t.items.iter().enumerate() {
        if given.contains(&g) {
            continue;
        }
        match &item.what {
            What::Statement {
                lit,
                said: Said::Known,
                ..
            } => {
                left.known(moved(*lit)).unwrap();
            }
            What::Statement { lit, .. } => {
                left.assume(moved(*lit), item.trust.unwrap()).unwrap();
            }
            What::Rule {
                body: Body::Never(of),
                ..
            } => {
                left.rule(Rule::never(of.iter().map(|l| moved(*l))))
                    .unwrap();
            }
            What::Rule {
                body: Body::If { when, then, .. },
                ..
            } => {
                let (when, then) = (
                    when.iter().map(|l| moved(*l)),
                    then.iter().map(|l| moved(*l)),
                );
                left.rule(Rule::when(when).then(then)).unwrap();
            }
            _ => unreachable!("only statements, exclusions and implications were stated"),
        }
    }
    assert_eq!(
        left.resolve(&ask(1), Limits::DEFAULT).status(),
        Status::Consistent
    );
    println!(
        "{} statements and rules given up of {}, at a cost of {}",
        given.len(),
        t.items.len(),
        repair.cost
    );
}

/// What is firm is read for all it rules out when assumptions keep turning up alone against
/// it, and not for one or two: that is what a call contradicted by its host shows, and the
/// pass reads every firm clause of the host. A bound call on a sound host of ten thousand
/// claims cost a tenth more for it.
#[test]
fn the_firm_part_is_read_once_and_only_when_it_pays() {
    let passes = || engine::PASSES.with(|passes| passes.get());
    let ask = Query {
        why: vec![],
        repairs: 2,
        consequences: false,
    };
    // Forty chains that hold, each with its head assumed and one claim known; then two
    // assumptions that what is known rules out, and a pair that exclude each other.
    let mut t = Theory::new();
    for chain in 0..40 {
        let links: Vec<Lit> = (0..5)
            .map(|i| t.claim(&format!("c{chain}l{i}")).unwrap())
            .collect();
        t.assume(links[0], 2).unwrap();
        t.known(links[3]).unwrap();
        for pair in links.windows(2) {
            t.rule(Rule::when([pair[0]]).then([pair[1]])).unwrap();
        }
        if chain < 2 {
            let against = t.claim(&format!("against{chain}")).unwrap();
            t.assume(against, 3).unwrap();
            t.rule(Rule::never([against, links[4]])).unwrap();
        }
    }
    let (a, b) = (t.claim("a").unwrap(), t.claim("b").unwrap());
    t.assume(a, 1).unwrap();
    t.assume(b, 2).unwrap();
    t.rule(Rule::never([a, b])).unwrap();
    let before = passes();
    let answer = t.resolve(&ask, Limits::DEFAULT);
    assert!(answer.cheapest_proved());
    assert_eq!(answer.repairs()[0].give_up.len(), 3);
    assert_eq!(
        passes(),
        before,
        "two assumptions ruled out, and the firm part read for them"
    );

    // A refuted claim and those that rest on it: read once, however many they are.
    for dependents in [40, 400] {
        let t = refuted_with_dependents(dependents, false);
        let before = passes();
        let answer = t.resolve(&ask, Limits::DEFAULT);
        assert_eq!(answer.repairs()[0].give_up.len(), dependents + 1);
        assert_eq!(passes(), before + 1, "{dependents}");
    }

    // Six assumptions that what is firm rules out, none of which propagation alone shows:
    // each takes two claims that can then be neither true nor false. Read at the third,
    // for nothing, and not again at the three after it.
    let mut t = Theory::new();
    for i in 0..40 {
        let x = t.claim(&format!("x{i}")).unwrap();
        t.assume(x, 1 + (i % 4) as u32).unwrap();
        if i < 6 {
            let (p, q) = (
                t.claim(&format!("p{i}")).unwrap(),
                t.claim(&format!("q{i}")).unwrap(),
            );
            for (p, q) in [(p, q), (!p, q), (p, !q), (!p, !q)] {
                t.rule(Rule::any([!x, p, q])).unwrap();
            }
        }
    }
    let before = passes();
    let answer = t.resolve(&ask, Limits::DEFAULT);
    assert!(answer.cheapest_proved() && answer.no_other_repair());
    assert_eq!(answer.repairs().len(), 1);
    assert_eq!(answer.repairs()[0].give_up.len(), 6);
    assert_eq!(passes(), before + 1);
}

/// What the firm part is found to rule out in one pass cannot hold with it: on torn
/// theories of a few groups, each assumption or abandonable rule so found is refuted with
/// what is firm by a search that shares nothing with the engine.
#[test]
fn what_is_ruled_out_at_once_cannot_hold() {
    use crate::cdcl_open::{Budget, Options, Witness, solve};
    let ample = Budget {
        conflicts: 1_000_000,
        decisions: 50_000_000,
        propagations: 2_000_000_000,
        steps: 20_000_000_000,
    };
    let has_model =
        |vars: usize, clauses: &[Vec<i32>]| match solve(vars, clauses, ample, Options::default())
            .expect("it loads")
            .witness
        {
            Witness::Model(_) => true,
            Witness::Refuted { .. } => false,
            Witness::Unknown => panic!("a few groups, undecided"),
        };
    let mut rng = Rng(0x0077_0a11_ed00_7001);
    let (mut theories, mut found, mut soft, mut untenable) = (0, 0, 0, 0);
    for case in 0..600 {
        let groups = 2 + rng.below(12);
        let request = torn_request(&mut rng, groups);
        let Ok((theory, _)) = Theory::parse(&request) else {
            continue;
        };
        let firm: Vec<usize> = (0..theory.items.len())
            .filter(|&g| theory.items[g].trust.is_none())
            .collect();
        let written = engine::Engine::new(&theory, Limits::DEFAULT);
        let (vars, clauses) = written.clauses_of(&firm, None);
        if !has_model(vars, &clauses) {
            continue;
        }
        theories += 1;
        let ruled_out = engine::Engine::new(&theory, Limits::DEFAULT).ruled_out();
        for g in 0..theory.items.len() {
            if theory.items[g].trust.is_none() {
                continue;
            }
            soft += 1;
            let mut with = firm.clone();
            with.push(g);
            let (vars, clauses) = written.clauses_of(&with, None);
            let holds = has_model(vars, &clauses);
            untenable += usize::from(!holds);
            if ruled_out.contains(&g) {
                assert!(
                    !holds,
                    "case {case}: {g} holds with what is firm\n{request}"
                );
                found += 1;
            }
        }
        assert!(
            ruled_out.iter().all(|&g| theory.items[g].trust.is_some()),
            "case {case}"
        );
    }
    println!(
        "{theories} theories, {soft} assumptions and abandonable rules: {untenable} cannot hold \
         with what is firm, {found} of them found by propagation alone"
    );
    assert!(theories > 300 && found > 50 && found <= untenable);
}

/// A host of `n` claims in chains of `part`, a few assumed, a few known; one part in
/// `torn` is torn by its own statements (none when `torn` is 0).
fn host_in_parts(n: usize, part: usize, torn: usize) -> Theory {
    let mut t = Theory::new();
    let lits: Vec<Lit> = (0..n).map(|i| t.claim(&format!("c{i}")).unwrap()).collect();
    for i in 0..n {
        if (i + 1) % part != 0 && i + 1 < n {
            t.rule(Rule::when([lits[i]]).then([lits[i + 1]])).unwrap();
        }
        if i % 7 == 0 {
            t.assume(lits[i], 1 + (i % 5) as u32).unwrap();
        }
        if i % 97 == 3 {
            t.known(lits[i]).unwrap();
        }
        if torn > 0 && (i / part) % torn == 1 {
            if i % part == 0 {
                t.assume(lits[i], 3).unwrap();
            }
            if i % part == part - 1 {
                t.known(!lits[i]).unwrap();
            }
        }
    }
    t
}

/// Reducing a conflict costs what the conflict holds, not what the host holds: the same
/// statements, buried among the same number of others, cost the same work in a host ten
/// times the size.
#[test]
fn reducing_a_conflict_does_not_cost_the_host() {
    let mut costs = vec![];
    for n in [2_000usize, 20_000] {
        let theory = host_in_parts(n, 10, 50);
        // The first torn part: c10 assumed, nine rules down to c19, c19 known false.
        let query = Query {
            why: vec![],
            repairs: 0,
            consequences: false,
        };
        let answer = engine::Engine::new(&theory, Limits::DEFAULT).answer(&query);
        let conflict = answer.conflict().expect("torn");
        let mut set: Vec<usize> = conflict.items.iter().map(|item| item.index()).collect();
        let kept = set.len();
        // Buried among forty statements of sound parts.
        let others: Vec<usize> = (0..theory.items.len())
            .filter(|g| !set.contains(g))
            .take(40)
            .collect();
        set.extend(others);
        set.sort_unstable();
        let mut engine = engine::Engine::new(&theory, Limits::DEFAULT);
        let before = engine.worked();
        let (again, smallest) = engine.reduce(set, None);
        assert!(smallest && again.len() == kept, "{n}: {again:?}");
        costs.push(engine.worked() - before);
    }
    println!("steps to reduce the same conflict: {costs:?}");
    // Read on the whole host instead, it costs 111 317 then 1 107 788 steps.
    assert!(
        costs[1] < 20_000 && costs[1] < costs[0] + costs[0] / 4,
        "{costs:?}"
    );
}

/// What a repair costs when there is much to repair: the figures of
/// `docs/harnais-raisonnement-verifie.md`.
///
/// `cargo test --release -p this-inert-generator --features harness repair_scale -- --ignored --nocapture`.
#[test]
#[ignore = "measures time; run by hand"]
fn repair_scale() {
    use std::time::Instant;
    let timed = |theory: &Theory, ask: &Query, limits: Limits| {
        let start = Instant::now();
        let answer = theory.resolve(ask, limits);
        (start.elapsed().as_secs_f64() * 1e3, answer)
    };
    let said = |answer: &Answer| match answer.repairs().first() {
        Some(repair) if answer.cheapest_proved() => {
            format!("gives up {}, proved the cheapest", repair.give_up.len())
        }
        Some(repair) => format!("gives up {}, not proved the cheapest", repair.give_up.len()),
        None => "no repair".to_string(),
    };
    let ask = |consequences: bool| Query {
        why: vec![],
        repairs: 1,
        consequences,
    };
    for conflicts in [20usize, 30, 100, 300, 1_000, 3_000] {
        let (theory, _) = conflicts_apart(conflicts);
        let (alone, answer) = timed(&theory, &ask(false), Limits::DEFAULT);
        let (listed, _) = timed(&theory, &ask(true), Limits::DEFAULT);
        println!(
            "{conflicts} conflicts apart: {alone:.1} ms ({}), {listed:.1} ms with what follows \
             listed",
            said(&answer)
        );
    }
    for dependents in [100usize, 300, 1_000, 3_000, 10_000] {
        let theory = refuted_with_dependents(dependents, false);
        let (firm, answer) = timed(&theory, &ask(false), Limits::DEFAULT);
        let theory = refuted_with_dependents(dependents, true);
        let (cut, other) = timed(&theory, &ask(false), Limits::DEFAULT);
        println!(
            "a refuted claim and {dependents} that rest on it: {firm:.1} ms ({}); with one tie \
             in ten that can be cut {cut:.1} ms ({})",
            said(&answer),
            said(&other)
        );
    }
}

/// What a bound call costs, read on the whole host and on its parts, and what writing an
/// answer costs: the figures of `docs/harnais-raisonnement-verifie.md`.
///
/// `cargo test --release -p this-inert-generator --features harness bound_scale -- --ignored --nocapture`.
#[cfg(feature = "harness")]
#[test]
#[ignore = "measures time; run by hand"]
fn bound_scale() {
    use std::time::Instant;
    let ms = |from: Instant| from.elapsed().as_secs_f64() * 1e3;
    // The first call, then the median of seven.
    let timed = |tool: &ResolveTool, call: &Value| -> (f64, f64) {
        let start = Instant::now();
        let _ = tool.run(call);
        let first = ms(start);
        let mut after: Vec<f64> = (0..7)
            .map(|_| {
                let start = Instant::now();
                let _ = tool.run(call);
                ms(start)
            })
            .collect();
        after.sort_by(|a, b| a.total_cmp(b));
        (first, after[3])
    };
    let call = json!({"known": ["!c5"], "assumed": [{"claim": "c8", "trust": 3}], "repairs": 2});
    for (n, part, torn) in [
        (10_000, 10, 0),
        (10_000, 10, 50),
        (100_000, 10, 0),
        (100_000, 10, 50),
        (100_000, 1_000, 0),
    ] {
        let whole = timed(
            &ResolveTool::over(host_in_parts(n, part, torn)).whole(),
            &call,
        );
        let parts = timed(&ResolveTool::over(host_in_parts(n, part, torn)), &call);
        let start = Instant::now();
        let _ = host_in_parts(n, part, torn);
        let build = ms(start);
        let live = timed(
            &ResolveTool::over_live(move || host_in_parts(n, part, torn)),
            &call,
        );
        println!(
            "{n} claims, parts of {part}, {}: whole {:.2} ms | parts {:.3} ms (first call {:.2} \
             ms) | live {:.2} ms, of which {build:.2} ms to build the host",
            if torn == 0 {
                "sound".to_string()
            } else {
                format!("one part in {torn} torn")
            },
            whole.1,
            parts.1,
            parts.0,
            live.1,
        );
    }
    let ask = Query {
        why: vec![],
        repairs: 1,
        consequences: true,
    };
    for n in [10_000, 30_000, 100_000] {
        let theory = host_in_parts(n, 10, 0);
        let start = Instant::now();
        let answer = theory.resolve(&ask, Limits::DEFAULT);
        let resolved = ms(start);
        let mut texts: Vec<(f64, usize)> = (0..5)
            .map(|_| {
                let start = Instant::now();
                let text = answer.text(&theory);
                (ms(start), text.len())
            })
            .collect();
        texts.sort_by(|a, b| a.0.total_cmp(&b.0));
        println!(
            "{n} claims read whole: resolved in {resolved:.1} ms, {} consequences, a text of {} \
             characters written in {:.2} ms",
            answer.consequences().len(),
            texts[2].1,
            texts[2].0,
        );
    }
}

/// `cargo test --release -p this-inert-generator resolve_scale -- --ignored --nocapture`.
#[test]
#[ignore = "measures time; run by hand"]
fn resolve_scale() {
    use std::time::Instant;
    let timed = |name: &str, request: Value, limits: Limits| {
        let start = Instant::now();
        let (theory, query) = Theory::parse(&request).unwrap();
        let answer = theory.resolve(&query, limits);
        let v = answer.json(&theory);
        let elapsed = start.elapsed();
        let certificate = match v.get("conflict") {
            None => "n/a",
            Some(c) => c["by"].as_str().unwrap_or("unverified"),
        };
        println!(
            "{name}: {elapsed:?} — {} — refutation={certificate} — {} consequences, {} unexamined, {} repairs, {} conflicts",
            v["status"],
            answer.consequences().len(),
            answer.unexamined(),
            answer.repairs().len(),
            answer.conflicts(),
        );
    };
    for n in [50, 200, 1_000, 4_000] {
        let rules: Vec<Value> = (0..n)
            .map(|i| json!({"if": [format!("c{i}")], "then": [format!("c{}", i + 1)]}))
            .collect();
        timed(
            &format!("chain {n}"),
            json!({"known": ["c0"], "rules": rules}),
            Limits::DEFAULT,
        );
    }
    for n in [50u64, 200, 1_000, 3_000] {
        // A graph of claims: each rests on two earlier ones, one in three on a premise
        // nobody observed as well; a tenth of the claims are observed, a few premises are
        // assumed, one rule in ten can be given up, and ten assumptions deny what follows.
        let mut rng = Rng(n + 1);
        let mut rules = vec![];
        for i in n / 10..n {
            let mut when = vec![format!("c{}", rng.below(i)), format!("c{}", rng.below(i))];
            if rng.below(3) == 0 {
                when.push(format!("u{}", rng.below(n / 10 + 1)));
            }
            let mut rule = json!({"if": when, "then": [format!("c{i}")]});
            if rng.below(10) == 0 {
                rule["trust"] = json!(1 + rng.below(5));
            }
            rules.push(rule);
        }
        let known: Vec<String> = (0..n / 10).map(|i| format!("c{i}")).collect();
        let mut assumed: Vec<Value> = (0..n / 20)
            .map(|j| json!({"claim": format!("u{j}"), "trust": 1 + j % 5}))
            .collect();
        for k in 0..10 {
            assumed.push(json!({"claim": format!("!c{}", n / 2 + k * n / 20), "trust": 2}));
        }
        let request = json!({"known": known, "assumed": assumed, "rules": rules, "repairs": 3});
        timed(&format!("graph {n}"), request.clone(), Limits::DEFAULT);
        timed(&format!("graph {n}, quick"), request.clone(), Limits::QUICK);
        let mut asked = request;
        asked["why"] = json!([format!("c{}", n - 1), format!("c{}", n / 2)]);
        asked["consequences"] = json!(false);
        timed(&format!("graph {n}, two whys only"), asked, Limits::DEFAULT);
    }
    for n in [6, 7, 8, 9] {
        timed(&format!("pigeons {n}"), pigeons(n), Limits::DEFAULT);
        timed(&format!("pigeons {n}, quick"), pigeons(n), Limits::QUICK);
    }
    for scale in [1u64, 4, 16, 64, 256] {
        let limits = Limits {
            search: Budget {
                conflicts: 125 * scale,
                decisions: 2_500 * scale,
                propagations: 25_000 * scale,
                steps: 250_000 * scale,
            },
            checks: 250_000 * scale,
        };
        timed(&format!("pigeons 9, limits x{scale}"), pigeons(9), limits);
    }
    // A host's own graph, built without a request: no bound of a request applies.
    for n in [10_000u32, 100_000] {
        let start = Instant::now();
        let mut rng = Rng(u64::from(n));
        let mut t = Theory::new();
        let c: Vec<Lit> = (0..n).map(|i| t.claim(&format!("c{i}")).unwrap()).collect();
        for i in n / 10..n {
            let (a, b) = (rng.below(u64::from(i)), rng.below(u64::from(i)));
            t.rule(Rule::when([c[a as usize], c[b as usize]]).then([c[i as usize]]))
                .unwrap();
        }
        for &known in &c[..n as usize / 10] {
            t.known(known).unwrap();
        }
        for k in 0..10 {
            t.assume(!c[(n / 2 + k * n / 20) as usize], 2).unwrap();
        }
        let built = start.elapsed();
        let answer = t.resolve(&Query::default(), Limits::DEFAULT);
        println!(
            "host graph {n}: built in {built:?}, answered in {:?} — {:?} — {} consequences, {} unexamined, {} repairs",
            start.elapsed() - built,
            answer.status(),
            answer.consequences().len(),
            answer.unexamined(),
            answer.repairs().len(),
        );
    }
    // Diagnosis: a chain of steps each assumed to work, and a failure observed at the end.
    for n in [10, 100, 1_000] {
        let mut rules = vec![];
        let mut assumed = vec![];
        for i in 0..n {
            assumed.push(json!({"claim": format!("ok{i}"), "trust": 1 + i % 7}));
            rules.push(
                json!({"if": [format!("s{i}"), format!("ok{i}")], "then": [format!("s{}", i + 1)]}),
            );
        }
        let request = json!({"known": ["s0", format!("!s{n}")], "assumed": assumed, "rules": rules,
            "repairs": 5, "consequences": false});
        timed(&format!("diagnosis {n}"), request, Limits::DEFAULT);
    }
}

#[test]
fn guarded_choices_do_not_create_certain_facts() {
    let mut t = Theory::new();
    t.choice("host", &["confirmed"]).unwrap();
    t.begin_guarded_call();
    assert!(t.extend(&json!({"choices":{"release":["ok"]}})).is_err());
    assert!(t.pick("release", "ok").is_err());
    let q = t
        .extend(&json!({
            "choices": [{"name": "release", "values": ["ok", "pending"]}],
            "known": ["release=ok"], "why": ["release=ok"]
        }))
        .unwrap();
    let a = t.resolve(&q, Limits::DEFAULT);
    assert_eq!(
        a.follows(t.pick("host", "confirmed").unwrap()),
        Some(Level::Certain)
    );
    assert_eq!(
        a.follows(t.pick("release", "ok").unwrap()),
        Some(Level::Expected)
    );
    assert_eq!(a.reasons()[0].level, Some(Level::Expected));
}

#[test]
fn guarded_repairs_use_host_loss_before_call_loss() {
    for guarded in [true, false] {
        let mut t = Theory::new();
        let ready = t.claim("ready").unwrap();
        t.assume(ready, 1).unwrap();
        if guarded {
            t.begin_guarded_call();
        } else {
            t.begin_call();
        }
        let q = t
            .extend(&json!({
                "assumed": [{"claim": "!ready", "trust": 1000}, {"claim": "!ready", "trust": 1000}],
                "repairs": 3
            }))
            .unwrap();
        let a = t.resolve(&q, Limits::DEFAULT);
        let v = a.json(&t);
        assert!(a.cheapest_proved() && a.no_other_repair(), "{v}");
        assert_eq!(a.repairs().len(), 2);
        if guarded {
            assert_eq!(v["repair_order"], json!(["host_cost", "call_cost"]));
            assert!(a.text(&t).contains("proved optimal in this order"));
            assert_eq!(v["repairs"][0]["host_cost"], 0);
            assert_eq!(v["repairs"][0]["call_cost"], 2000);
            assert_eq!(v["repairs"][0]["cost"], 2000);
            assert_eq!(v["repairs"][1]["host_cost"], 1);
            assert_eq!(v["repairs"][1]["call_cost"], 0);
            assert_eq!(a.follows(ready), Some(Level::Repaired));
        } else {
            assert_eq!(a.repairs()[0].cost, 1);
            assert_eq!(a.repairs()[1].cost, 2000);
            assert!(v.get("repair_order").is_none());
        }
    }
}

#[test]
fn a_guarded_known_cannot_displace_a_host_assumption_first() {
    let mut t = Theory::new();
    let ready = t.claim("ready").unwrap();
    t.assume(ready, 1).unwrap();
    t.begin_guarded_call();
    let q = t.extend(&json!({"known":["!ready"],"repairs":2})).unwrap();
    let a = t.resolve(&q, Limits::DEFAULT);
    assert_eq!(t.origin_of(a.repairs()[0].give_up[0]), Origin::Call);
    assert_eq!(a.repairs()[0].cost, 1000);
    assert_eq!(a.follows(ready), Some(Level::Repaired));
}

#[cfg(feature = "harness")]
fn scope_of(outcome: &this_harness::Outcome) -> Option<Value> {
    let fields = outcome.structured.as_ref().and_then(Value::as_object)?;
    fields.get("scope").cloned()
}

/// A door behind a key (known), and a lamp that nothing links to it (assumed).
#[cfg(feature = "harness")]
fn door_and_lamp() -> Theory {
    let mut t = Theory::new();
    let (key, door) = (t.claim("key").unwrap(), t.claim("door").unwrap());
    let (lamp, light) = (t.claim("lamp").unwrap(), t.claim("light").unwrap());
    t.known(key).unwrap();
    t.implies(key, door).unwrap();
    t.assume(lamp, 2).unwrap();
    t.implies(lamp, light).unwrap();
    t
}

#[cfg(feature = "harness")]
#[test]
fn a_host_rule_that_names_nothing_is_not_left_out_of_a_reading_by_parts() {
    // "At least one of its supporters", for a claim that has none: the rule names no claim,
    // so it is in no part, and it cannot hold. A reading by parts would never see it and
    // would say that the rest holds together.
    let call = json!({"why": ["door"]});
    let mut typed = door_and_lamp();
    typed.rule(Rule::at_least(1, Vec::new())).unwrap();
    let written = Theory::parse(&json!({
        "known": ["key"],
        "assumed": [{"claim": "lamp", "trust": 2}],
        "rules": [
            {"if": ["key"], "then": ["door"]},
            {"if": ["lamp"], "then": ["light"]},
            {"at_least": 1, "of": []},
        ],
    }))
    .expect("the host reads")
    .0;
    for host in [typed, written] {
        let whole = ResolveTool::over(host.clone()).whole().run(&call);
        assert!(whole.text.starts_with("CONTRADICTION"), "{}", whole.text);
        let parts = ResolveTool::over(host).run(&call);
        assert_eq!(parts.text, whole.text);
        assert_eq!(parts.structured, whole.structured);
        assert!(scope_of(&parts).is_none(), "{}", parts.text);
    }
    // Without that rule the same call is read on its part.
    let parts = ResolveTool::over(door_and_lamp()).run(&call);
    let held = json!({"read": 2, "of": 4, "rest": "holds", "torn": 0});
    assert_eq!(scope_of(&parts), Some(held), "{}", parts.text);
}

/// The parts of a host that do not hold together are found on one engine over the whole
/// host, not one engine a part. Confronted with each part read on its own: within ample
/// limits, the same parts exactly; within short ones, never a part called torn that holds,
/// never a torn part left for sound.
#[cfg(feature = "harness")]
#[test]
fn the_torn_parts_of_a_host_are_found_on_one_engine() {
    use super::focus::Parts;
    let alone = Query {
        why: vec![],
        repairs: 1,
        consequences: false,
    };
    let mut rng = Rng(0x7012_9a27_5000_0001);
    let (mut hosts, mut parts_seen, mut torn_seen, mut cut, mut left_open) = (0, 0, 0, 0, 0);
    let searches = || engine::SEARCHES.with(|searches| searches.get());
    let mut searched = 0;
    for case in 0..500 {
        let groups = 2 + rng.below(40);
        let request = torn_request(&mut rng, groups);
        let Ok((host, _)) = Theory::parse(&request) else {
            continue;
        };
        let parts = Parts::of(&host);
        if parts.loose() {
            continue;
        }
        let part_of = parts.part_of_items(&host);
        // Each part on its own, with all the room it needs.
        let mut truth = BTreeSet::new();
        for part in parts.stated() {
            let reach = parts.take(&host, &BTreeSet::from([part])).expect("a part");
            match reach.theory.resolve(&alone, Limits::DEFAULT).status() {
                Status::Consistent => {}
                Status::Conflict | Status::Contradiction => {
                    truth.insert(part);
                }
                Status::Open => panic!("case {case}: a part of a few claims left open"),
            }
        }
        hosts += 1;
        parts_seen += parts.stated().count();
        torn_seen += truth.len();
        // As a host is judged: an engine that knows only what is of a part.
        let read = |item: usize| part_of[item].is_some();
        let before = searches();
        let (torn, open) = engine::Engine::over(&host, Limits::DEFAULT, read)
            .torn_parts(&part_of, &parts.certain().collect::<Vec<_>>())
            .expect("within the limits");
        searched += usize::from(searches() > before);
        assert_eq!(torn, truth, "case {case}\n{request}");
        assert!(open.is_empty(), "case {case}: {open:?} left open");

        // Short of work: less is said, nothing false.
        for _ in 0..4 {
            let scale = 1u64 << rng.below(9);
            let limits = Limits {
                search: Budget {
                    conflicts: rng.below(6) * scale,
                    decisions: rng.below(40) * scale,
                    propagations: rng.below(400) * scale,
                    steps: rng.below(4_000) * scale,
                },
                checks: rng.below(4_000) * scale,
            };
            let certain: Vec<(u32, bool)> = parts.certain().collect();
            let mut engine = engine::Engine::over(&host, limits, read);
            let Some((torn, open)) = engine.torn_parts(&part_of, &certain) else {
                cut += 1;
                continue;
            };
            assert!(
                torn.is_subset(&truth),
                "case {case}: {torn:?} called torn, {truth:?} are"
            );
            let said: BTreeSet<u32> = torn.union(&open).copied().collect();
            assert!(
                truth.is_subset(&said),
                "case {case}: a torn part left for sound"
            );
            left_open += open.len();
        }
    }
    println!(
        "{hosts} hosts, {searched} of them with a part to search, {parts_seen} parts of which \
         {torn_seen} torn; within short limits {cut} readings refused and {left_open} parts \
         left open"
    );
    assert!(
        hosts > 300 && torn_seen > 500 && cut > 30,
        "{hosts} {torn_seen} {cut}"
    );
    assert!(searched > 50 && left_open > 100, "{searched} {left_open}");
}

/// A refutation is laid on a part only when it names that part and no other. Parts share
/// nothing, so it always does: here the same rules are handed out as no reading of a host
/// would, to three parts and then to none.
#[cfg(feature = "harness")]
#[test]
fn a_refutation_not_laid_on_one_part_tears_none() {
    use super::focus::Parts;
    // Three claims of which each two differ, which cannot be: two rules for each pair, and
    // a claim apart. Propagation says nothing of it, and neither does having none of the
    // claims hold, or all of them.
    let mut t = Theory::new();
    let claims = ["p", "q", "r"].map(|name| t.claim(name).unwrap());
    for (a, b) in [(0, 1), (1, 2), (0, 2)] {
        let (a, b) = (claims[a], claims[b]);
        t.rule(Rule::any([a, b])).unwrap();
        t.rule(Rule::never([a, b])).unwrap();
    }
    let apart = t.claim("apart").unwrap();
    t.known(apart).unwrap();
    assert_eq!(t.items.len(), 7);
    let searches = || engine::SEARCHES.with(|searches| searches.get());
    let read = |part_of: &[Option<u32>]| {
        let before = searches();
        let found = engine::Engine::new(&t, Limits::DEFAULT)
            .torn_parts(part_of, &[])
            .expect("within the limits");
        (found, searches() - before)
    };
    let set = |parts: &[u32]| parts.iter().copied().collect::<BTreeSet<u32>>();

    // As the host is: one part of six rules, torn, and a search says so.
    let parts = Parts::of(&t);
    let as_it_is = parts.part_of_items(&t);
    let rules = as_it_is[0].expect("a part");
    assert!(as_it_is[..6].iter().all(|&part| part == Some(rules)));
    assert_eq!(read(&as_it_is), ((set(&[rules]), set(&[])), 1));

    // Handed out to three parts, a pair each: none is called torn, and all are left to be
    // read alone.
    let handed = [0, 0, 1, 1, 2, 2, 3].map(Some);
    assert_eq!(read(&handed), ((set(&[]), set(&[0, 1, 2])), 1));

    // To none: what is of no part says nothing but what is certain, and is not read.
    let none = [None, None, None, None, None, None, Some(3)];
    assert_eq!(read(&none), ((set(&[]), set(&[])), 0));
}

/// The parts torn by what propagation alone shows are all named by one propagation over the
/// host, and the search is left with the others: eight hundred parts where what is known
/// contradicts itself, at once or down a chain, seven that only a search refutes, in a host
/// of two thousand groups of claims. Found a search each, the eight hundred would each read
/// the host again.
///
/// A claim held as known cuts its group: the chain known at one end and known false at the
/// other is torn between the two, in the part that is read with both, and the part before
/// it holds. Each refutation is laid on the part it is of, not on the part of the claims
/// held as known.
#[cfg(feature = "harness")]
#[test]
fn parts_torn_in_plain_sight_cost_one_propagation() {
    use super::focus::Parts;
    let mut t = Theory::new();
    // The statements and rules of each corner, and whether it holds together.
    let mut corners: Vec<(std::ops::Range<usize>, bool)> = vec![];
    for part in 0..2_000u32 {
        let links: Vec<Lit> = (0..6)
            .map(|i| t.claim(&format!("p{part}c{i}")).unwrap())
            .collect();
        let first = t.items.len();
        if part % 331 == 7 {
            // Known, and with it two claims that can be neither true nor false: no clause
            // is emptied before one of the two is tried.
            let (x, p, q) = (links[0], links[1], links[2]);
            t.known(x).unwrap();
            for (p, q) in [(p, q), (!p, q), (p, !q), (!p, !q)] {
                t.rule(Rule::any([!x, p, q])).unwrap();
            }
            corners.push((first..t.items.len(), false));
            continue;
        }
        for pair in links.windows(2) {
            t.rule(Rule::when([pair[0]]).then([pair[1]])).unwrap();
        }
        t.assume(links[0], 2).unwrap();
        if part % 5 == 1 {
            // Known at one end, known false at the other: torn between the two, where
            // what follows from the one meets what follows from the other.
            t.known(links[1]).unwrap();
            t.known(!links[5]).unwrap();
        } else if part % 5 == 3 {
            // Known and known false: emptied before anything is propagated. Held both
            // ways, the claim is not one that links nothing.
            t.known(links[2]).unwrap();
            t.known(!links[2]).unwrap();
        }
        corners.push((first..t.items.len(), !matches!(part % 5, 1 | 3)));
    }
    let parts = Parts::of(&t);
    let part_of = parts.part_of_items(&t);
    let searches = || engine::SEARCHES.with(|searches| searches.get());
    let mut engine = engine::Engine::new(&t, Limits::DEFAULT);
    let before = searches();
    let (torn, open) = engine
        .torn_parts(&part_of, &parts.certain().collect::<Vec<_>>())
        .expect("within the limits");
    let asked = searches() - before;
    // One part of each corner that does not hold, and none of the others.
    for (items, holds) in &corners {
        let of: BTreeSet<u32> = items.clone().filter_map(|at| part_of[at]).collect();
        let found = of.intersection(&torn).count();
        assert_eq!(found, usize::from(!holds), "{items:?}");
    }
    assert!(open.is_empty());
    println!(
        "{} parts torn of {}, {asked} searches",
        torn.len(),
        parts.count()
    );
    // One search for each of the seven; the rest is seen to hold without one.
    assert_eq!((torn.len(), asked), (804, 7));
}

#[cfg(feature = "harness")]
#[test]
fn a_part_the_limits_do_not_settle_is_not_said_to_be_torn() {
    // A third part that has a scenario, which three decisions do not find.
    let chain = |t: &mut Theory| {
        let xs: Vec<Lit> = (0..60)
            .map(|i| t.claim(&format!("x{i}")).unwrap())
            .collect();
        for pair in xs.windows(2) {
            t.rule(Rule::any(pair.to_vec())).unwrap();
        }
        for seven in xs.chunks(7) {
            t.rule(Rule::at_most(4, seven.to_vec())).unwrap();
        }
    };
    let mut host = door_and_lamp();
    chain(&mut host);
    let mut small = Limits::DEFAULT;
    small.search.conflicts = 1;
    small.search.decisions = 3;
    let call = json!({"why": ["door"]});

    // The whole host, within the same limits, says that it does not know.
    let whole = ResolveTool::over(host.clone())
        .with_limits(small)
        .whole()
        .run(&call);
    assert!(whole.text.starts_with("UNKNOWN"), "{}", whole.text);
    // And it holds together, given the time.
    let given_time = ResolveTool::over(host.clone()).whole().run(&json!({}));
    assert!(
        given_time.text.starts_with("CONSISTENT"),
        "{}",
        given_time.text
    );

    let tool = ResolveTool::over(host.clone()).with_limits(small);
    let answer = tool.run(&call);
    let scope = scope_of(&answer).expect("a scope");
    assert_eq!(
        (&scope["rest"], &scope["torn"], &scope["unsettled"]),
        (&json!("unsettled"), &json!(0), &json!(1)),
        "{}",
        answer.text
    );
    let last = answer.text.lines().last().expect("a last line");
    assert!(
        last.contains("1 of the host's parts were not settled within this call's limits"),
        "{last}"
    );
    assert!(!last.contains("do not hold together"), "{last}");

    // Other limits: what was found within the former ones is looked for again.
    let patient = tool.clone().with_limits(Limits::DEFAULT).run(&call);
    let held = scope_of(&patient).expect("a scope");
    assert_eq!((&held["rest"], &held["torn"]), (&json!("holds"), &json!(0)));
    assert!(held.get("unsettled").is_none(), "{held}");
    // The tool itself keeps its own limits and its own finding.
    assert_eq!(scope_of(&tool.run(&call)), Some(scope));

    // A part that is torn and another that is not settled: each is counted for what it is.
    let mut both = host;
    let light = both.lit("light").unwrap();
    both.known(!light).unwrap();
    let answer = ResolveTool::over(both.clone())
        .with_limits(small)
        .run(&call);
    let scope = scope_of(&answer).expect("a scope");
    assert_eq!(
        (&scope["rest"], &scope["torn"], &scope["unsettled"]),
        (&json!("torn"), &json!(1), &json!(1)),
        "{}",
        answer.text
    );
    // Limits that do not let the host be read in one go: its parts are read one by one,
    // and the torn one is found all the same.
    let mut blind = Limits::DEFAULT;
    blind.checks = 10;
    let unread = ResolveTool::over(both).with_limits(blind).run(&call);
    assert_eq!(
        scope_of(&unread).expect("a scope")["torn"],
        json!(1),
        "{}",
        unread.text
    );
    let last = answer.text.lines().last().expect("a last line");
    assert!(
        last.contains("1 of the host's parts do not hold together on their own")
            && last.contains("And 1 of the host's parts were not settled"),
        "{last}"
    );
}

#[cfg(feature = "harness")]
#[test]
fn a_call_about_nothing_is_a_question_on_the_whole_host() {
    // The lamp's part is in conflict. A call that names nothing and states nothing asks what
    // the host holds: it gets the host's conflict, not "consistent" for no statement read.
    let mut host = door_and_lamp();
    let light = host.lit("light").unwrap();
    host.known(!light).unwrap();
    for call in [
        json!({}),
        json!({"repairs": 2}),
        json!({"consequences": true}),
    ] {
        let whole = ResolveTool::over(host.clone()).whole().run(&call);
        assert!(whole.text.starts_with("CONFLICT"), "{}", whole.text);
        let parts = ResolveTool::over(host.clone()).run(&call);
        assert_eq!(parts.text, whole.text, "{call}");
        assert_eq!(parts.structured, whole.structured, "{call}");
    }
    // A call that states something of its own, which nothing in the host bears on, is
    // answered on that, and told of the part in conflict.
    let answer = ResolveTool::over(host).run(&json!({"known": ["weather"]}));
    let said = json!({"read": 0, "of": 5, "rest": "torn", "torn": 1});
    assert_eq!(scope_of(&answer), Some(said), "{}", answer.text);
    assert!(answer.text.starts_with("CONSISTENT"), "{}", answer.text);
}

#[test]
fn scope_names_come_from_literals_and_choice_declarations() {
    let names = mentioned(&json!({
        "choices": {"why": ["x", "off"]},
        "known": ["!door", " ! why = off "],
        "assumed": [{"claim": "trust", "trust": 2}, "!weather"],
        "what_if": ["waiver"],
        "rules": [
            {"name": "a label", "if": ["rule"], "then_any": ["key","!gate"]},
            {"at_least": 1, "of": ["light"]}
        ],
        "why": ["proof"], "consequences": true, "repairs": 2
    }));
    assert_eq!(
        names,
        [
            "door", "gate", "key", "light", "proof", "rule", "trust", "waiver", "weather", "why"
        ]
        .map(String::from)
        .into_iter()
        .collect()
    );
    assert_eq!(
        mentioned(&json!({"choices":[{"name":"repairs","values":["red","blue"]}]})),
        BTreeSet::from(["repairs".to_owned()])
    );
}

#[cfg(feature = "harness")]
#[test]
fn scope_names_do_not_make_a_field_or_a_label_into_a_claim() {
    let host = Theory::parse(
        &json!({"known":["repairs","consequences","door","why","!why","red","!red"]}),
    )
    .unwrap()
    .0;
    let fixed = ResolveTool::over(host.clone());
    let live = ResolveTool::over_live(move || host.clone());
    for tool in [fixed, live] {
        for call in [json!({"repairs":2}), json!({"consequences":true})] {
            let expected = tool.clone().whole().run(&call);
            let result = tool.run(&call);
            assert!(expected.text.starts_with("CONTRADICTION"));
            assert_eq!(result.structured, expected.structured, "{call}");
            assert_eq!(result.text, expected.text);
        }
        for call in [
            json!({"why":["door"]}),
            json!({"rules":[{"name":"red","if":["door"],"then":["outside"]}]}),
            json!({"choices":{"paint":["red","blue"]},"known":["door"]}),
        ] {
            let result = tool.run(&call);
            let scope = scope_of(&result).unwrap();
            assert_eq!(scope["read"], 1, "{call}: {}", result.text);
            assert_eq!(scope["torn"], 2);
            assert_eq!(result.structured.unwrap()["status"], "consistent");
        }
        let explicit = tool.run(&json!({"why":["why"]}));
        assert_eq!(explicit.structured.unwrap()["status"], "contradiction");
    }
}

#[cfg(feature = "harness")]
#[test]
fn scope_names_cannot_substitute_a_partial_graph_for_a_whole_read() {
    use graph::{Link, Standing};
    let toy = Toy {
        nodes: vec![
            Some(("door".into(), Standing::Known)),
            Some(("why".into(), Standing::Known)),
        ],
        names: vec!["door".into(), "why".into()],
        edges: vec![(1, 1, Link::Excludes)],
        counts: true,
        tells: false,
        read: Default::default(),
        claimed: Default::default(),
        reaching: Default::default(),
    };
    let tool = ResolveTool::over_graph(toy);
    let call = json!({"why":["door"]});
    let whole = tool.clone().whole().run(&call);
    assert!(
        whole.failed.is_some() && whole.structured.is_none(),
        "{}",
        whole.text
    );
    for values in [json!({}), json!({"repairs":2}), json!({"known":[]})] {
        let reply = tool.run(&values);
        assert!(
            reply.failed.is_some() && reply.structured.is_none(),
            "{}",
            reply.text
        );
    }
    assert!(tool.run(&json!({"repairs":0})).invalid_arguments);
    let literal_free = tool.run(&json!({"rules":[{"at_least":1,"of":[]}]}));
    assert_eq!(literal_free.structured.unwrap()["status"], "conflict");
    let local = tool.run(&call);
    assert_eq!(scope_of(&local).unwrap()["read"], 1);
    assert_eq!(local.structured.unwrap()["status"], "consistent");
    // The store holds "why" as known and rules it out by an edge of its own. Asked why of
    // it, a call reads all that names it and is shown the contradiction; a call that only
    // states it reads it as known, and nothing else in the store would give it.
    let explicit = tool.run(&json!({"why":["why"]}));
    assert_eq!(explicit.structured.unwrap()["status"], "contradiction");
    let stated = tool.run(&json!({"known":["why"]}));
    let scope = scope_of(&stated).unwrap();
    assert_eq!(
        (&scope["read"], &scope["known_named_elsewhere"]),
        (&json!(1), &Value::Null)
    );
    assert_eq!(stated.structured.unwrap()["status"], "consistent");
    let reach =
        ResolveTool::over_reach(|_| panic!("a partial reader cannot supply the whole host"));
    let reply = reach.named("my_tool").whole().run(&call);
    assert!(reply.failed.is_some() && reply.text.contains("my_tool"));
}

/// Every scenario of a small theory: each claim true or false, each choice at each value.
fn every_scenario(t: &Theory) -> Vec<Scenario> {
    let mut all = vec![Scenario {
        claims: vec![],
        picks: vec![],
    }];
    for _ in 0..t.claims.len() {
        all = all
            .into_iter()
            .flat_map(|s| {
                [false, true].map(|on| {
                    let mut next = s.clone();
                    next.claims.push(on);
                    next
                })
            })
            .collect();
    }
    for choice in t.choices.iter() {
        all = all
            .into_iter()
            .flat_map(|s| {
                (0..choice.values.len()).map(move |value| {
                    let mut next = s.clone();
                    next.picks
                        .push((0..choice.values.len()).map(|j| j == value).collect());
                    next
                })
            })
            .collect();
    }
    all
}

/// What the neighbours of a scenario show is true: against every scenario of the theory.
/// Whenever a statement is marked as needed, some scenario is accepted by every other
/// statement and refused by that one, with what was to be kept still holding.
#[test]
fn what_a_neighbouring_scenario_shows_is_so() {
    use super::rotation::Rotation;
    let mut rng = Rng(0x0707_a7e5_0000_0001);
    let (mut starts, mut shown, mut kept_back, mut cut) = (0, 0, 0, 0);
    for case in 0..1_500 {
        let groups = 1 + rng.below(3);
        let Ok((t, _)) = Theory::parse(&torn_request(&mut rng, groups)) else {
            continue;
        };
        let room: usize = t.choices.iter().map(|c| c.values.len()).product();
        if t.claims.len() > 11 || room > 64 || t.items.is_empty() {
            continue;
        }
        let all = every_scenario(&t);
        // A scope: every statement, or all but a few.
        let scope: Vec<usize> = (0..t.items.len()).filter(|_| rng.below(5) != 0).collect();
        let refusing = |s: &Scenario| -> Vec<usize> {
            scope
                .iter()
                .copied()
                .filter(|&g| !proof::holds(&t, g, s))
                .collect()
        };
        // Something to keep, now and then: a literal the scenario makes true.
        let mut rotation = Rotation::over(&t, &scope);
        for _ in 0..40 {
            let s = &all[rng.below(all.len() as u64) as usize];
            let [item] = refusing(s)[..] else {
                // A scenario that a statement does not refuse shows nothing of it.
                if let Some(&any) = scope.first() {
                    if proof::holds(&t, any, s) {
                        let mut needed = vec![false; t.items.len()];
                        let mut fuel = 1_000_000;
                        assert_eq!(rotation.around(s, any, None, &mut needed, &mut fuel), 0);
                        assert!(needed.iter().all(|on| !on), "case {case}");
                    }
                }
                continue;
            };
            let keep = (rng.below(3) == 0 && !t.claims.is_empty()).then(|| {
                let claim = rng.below(t.claims.len() as u64) as u32;
                let lit = t.literal(Atom::Claim(claim), true);
                if s.holds(lit) { lit } else { !lit }
            });
            let mut needed = vec![false; t.items.len()];
            // Short of fuel one time in four: less is shown, nothing false.
            let short = rng.below(4) == 0;
            let mut fuel = if short { rng.below(30) } else { 1_000_000 };
            let found = rotation.around(s, item, keep, &mut needed, &mut fuel);
            starts += 1;
            cut += usize::from(short && fuel == 0);
            assert!(needed[item], "case {case}: the statement it started from");
            assert_eq!(
                needed.iter().filter(|on| **on).count(),
                found + 1,
                "case {case}"
            );
            for other in (0..t.items.len()).filter(|&g| needed[g]) {
                assert!(
                    scope.contains(&other),
                    "case {case}: {other} is not looked at"
                );
                let witness = all
                    .iter()
                    .any(|w| refusing(w) == [other] && keep.is_none_or(|lit| w.holds(lit)));
                assert!(witness, "case {case}: nothing shows that {other} is needed");
            }
            shown += found;
            kept_back += usize::from(keep.is_some());
        }
    }
    println!(
        "{starts} scenarios, {shown} other statements shown to be needed; {kept_back} with \
         something to keep, {cut} cut short"
    );
    assert!(starts > 2_000 && shown > 1_000 && kept_back > 300 && cut > 500);
}

/// Down a chain of rules each of which is needed, the conflict is reduced and the reason
/// is told from a few searches, not one a rule: the neighbours of one scenario show the
/// rest. The answers are what they were.
#[test]
fn a_long_chain_costs_a_few_searches_not_one_a_rule() {
    let searches = || engine::SEARCHES.with(|searches| searches.get());
    // Thirty rules for a theory the engine reduces on its own solver, three thousand for
    // one it reduces apart.
    for links in [30usize, 3_000] {
        let mut t = Theory::new();
        let chain: Vec<Lit> = (0..=links)
            .map(|i| t.claim(&format!("c{i}")).unwrap())
            .collect();
        t.known(chain[0]).unwrap();
        for pair in chain.windows(2) {
            t.rule(Rule::when([pair[0]]).then([pair[1]])).unwrap();
        }
        // Why the last one holds: the first, and every rule, each of them needed.
        let query = Query {
            why: vec![chain[links]],
            repairs: 1,
            consequences: false,
        };
        let before = searches();
        let answer = engine::Engine::new(&t, Limits::DEFAULT).answer(&query);
        let asked = searches() - before;
        assert_eq!(answer.status(), Status::Consistent);
        let reason = &answer.why[0];
        assert_eq!(reason.from.len(), links + 1, "{links} links");
        assert!(reason.from.iter().all(|g| g.needed == Some(true)));
        println!("{links} links, why: {asked} searches");
        assert!(
            asked <= 12,
            "{links} links: {asked} searches for the reason"
        );

        // The last one known false: every statement is in the contradiction, and needed.
        let mut torn = t.clone();
        torn.known(!chain[links]).unwrap();
        let alone = Query {
            why: vec![],
            repairs: 1,
            consequences: false,
        };
        let before = searches();
        let answer = engine::Engine::new(&torn, Limits::DEFAULT).answer(&alone);
        let asked = searches() - before;
        assert_eq!(answer.status(), Status::Contradiction);
        let conflict = answer.conflict().expect("a contradiction");
        assert_eq!(conflict.items.len(), links + 2, "{links} links");
        assert!(conflict.smallest && conflict.proof.is_some());
        println!("{links} links, contradiction: {asked} searches");
        assert!(
            asked <= 12,
            "{links} links: {asked} searches for the conflict"
        );
    }

    // Three chains that one rule joins: from the scenario that breaks the joining rule,
    // each chain is gone down in turn, coming back to the rule between two of them.
    let mut t = Theory::new();
    let mut ends = vec![];
    for chain in ["a", "b", "c"] {
        let links: Vec<Lit> = (0..40)
            .map(|i| t.claim(&format!("{chain}{i}")).unwrap())
            .collect();
        t.known(links[0]).unwrap();
        for pair in links.windows(2) {
            t.rule(Rule::when([pair[0]]).then([pair[1]])).unwrap();
        }
        ends.push(links[39]);
    }
    let goal = t.claim("goal").unwrap();
    t.rule(Rule::when(ends).then([goal])).unwrap();
    let query = Query {
        why: vec![goal],
        repairs: 1,
        consequences: false,
    };
    let before = searches();
    let answer = engine::Engine::new(&t, Limits::DEFAULT).answer(&query);
    let asked = searches() - before;
    let reason = &answer.why[0];
    assert_eq!(reason.from.len(), 3 * 40 + 1);
    assert!(reason.from.iter().all(|g| g.needed == Some(true)));
    println!("three chains of 40 joined, why: {asked} searches");
    // No more than for one chain: a search for each chain would make six.
    assert!(asked <= 4, "{asked} searches for three chains joined");
}

/// What a long chain costs: the reason for its last claim, and the contradiction when that
/// claim is known false. Every statement is needed in both.
#[test]
#[ignore = "measures time; run by hand"]
fn chain_scale() {
    use std::time::Instant;
    for links in [100usize, 1_000, 10_000] {
        let mut t = Theory::new();
        let chain: Vec<Lit> = (0..=links)
            .map(|i| t.claim(&format!("c{i}")).unwrap())
            .collect();
        t.known(chain[0]).unwrap();
        for pair in chain.windows(2) {
            t.rule(Rule::when([pair[0]]).then([pair[1]])).unwrap();
        }
        let query = Query {
            why: vec![chain[links]],
            repairs: 1,
            consequences: false,
        };
        let start = Instant::now();
        let answer = t.resolve(&query, Limits::DEFAULT);
        let why = start.elapsed().as_secs_f64() * 1e3;
        let told = answer.why[0]
            .from
            .iter()
            .filter(|g| g.needed == Some(true))
            .count();
        let mut torn = t.clone();
        torn.known(!chain[links]).unwrap();
        let alone = Query {
            why: vec![],
            repairs: 1,
            consequences: false,
        };
        let start = Instant::now();
        let answer = torn.resolve(&alone, Limits::DEFAULT);
        let conflict = start.elapsed().as_secs_f64() * 1e3;
        let c = answer.conflict().expect("a contradiction");
        println!(
            "{links} links: why {why:.2} ms ({told} of {} grounds told needed); contradiction \
             {conflict:.2} ms ({} statements, smallest: {}, proved: {})",
            links + 1,
            c.items.len(),
            c.smallest,
            c.proof.is_some()
        );
    }
}

/// What is known, reduced to what a certain consequence rests on: the statements kept
/// cannot hold with the consequence denied, and each of them is needed for that. Checked by
/// another search on their clauses, in theories the engine reduces on its own solver and
/// in theories it reduces apart.
#[test]
fn what_a_consequence_rests_on_needs_each_statement_with_it_denied() {
    use crate::cdcl_open::{Budget, Options, Witness, solve};
    let ample = Budget {
        conflicts: 1_000_000,
        decisions: 50_000_000,
        propagations: 2_000_000_000,
        steps: 20_000_000_000,
    };
    let has_model =
        |vars: usize, clauses: &[Vec<i32>]| match solve(vars, clauses, ample, Options::default())
            .expect("it loads")
            .witness
        {
            Witness::Model(_) => true,
            Witness::Refuted { .. } => false,
            Witness::Unknown => panic!("a handful of statements, undecided"),
        };
    let mut rng = Rng(0x00de_41ed_0000_0001);
    let (mut reduced, mut kept_in_all, mut longest, mut large) = (0, 0, 0, 0);
    for case in 0..400 {
        // Claims in layers: each follows from one or two before it, some by way of a claim
        // that must be false and a rule that wants exactly one of the two. A few rules more
        // say what cannot go together. One theory in ten is large enough to be reduced apart.
        let n = if case % 10 == 0 {
            300 + rng.below(60) as usize
        } else {
            8 + rng.below(12) as usize
        };
        let mut theory = Theory::new();
        let c: Vec<Lit> = (0..n)
            .map(|i| theory.claim(&format!("c{i}")).unwrap())
            .collect();
        let d: Vec<Lit> = (0..n)
            .map(|i| theory.claim(&format!("d{i}")).unwrap())
            .collect();
        theory.known(c[0]).unwrap();
        theory.known(c[1]).unwrap();
        for i in 2..n {
            for _ in 0..1 + rng.below(2) {
                let from = c[rng.below(i as u64) as usize];
                match rng.below(4) {
                    0 => {
                        let other = c[rng.below(i as u64) as usize];
                        theory.rule(Rule::when([from, other]).then([c[i]])).unwrap();
                    }
                    1 => {
                        // By way of a claim that is false: exactly one of the two holds.
                        theory.rule(Rule::when([from]).then([!d[i]])).unwrap();
                        theory.rule(Rule::exactly(1, [d[i], c[i]])).unwrap();
                    }
                    _ => {
                        theory.rule(Rule::when([from]).then([c[i]])).unwrap();
                    }
                }
            }
        }
        for _ in 0..n / 3 {
            let (i, j) = (rng.below(n as u64) as usize, rng.below(n as u64) as usize);
            match rng.below(3) {
                0 => theory.rule(Rule::at_most(1, [d[i], c[j]])).unwrap(),
                1 => theory.rule(Rule::any([!d[i], c[j], d[j]])).unwrap(),
                _ => theory.rule(Rule::never([d[i], d[j], c[i]])).unwrap(),
            };
        }
        let listing = Query {
            why: vec![],
            repairs: 1,
            consequences: true,
        };
        let answer = engine::Engine::new(&theory, Limits::DEFAULT).answer(&listing);
        if !answer.known_holds() {
            continue;
        }
        let firm: Vec<usize> = (0..theory.items.len())
            .filter(|&g| theory.items[g].trust.is_none())
            .collect();
        let certain: Vec<Lit> = answer
            .consequences
            .iter()
            .filter(|c| c.level == Level::Certain)
            .map(|c| c.lit)
            .collect();
        let written = engine::Engine::new(&theory, Limits::DEFAULT);
        // The last ones listed are the deepest.
        for &lit in certain.iter().rev().take(6) {
            let denied = Some(!lit);
            let mut engine = engine::Engine::new(&theory, Limits::DEFAULT);
            let (kept, smallest) = engine.reduce(firm.clone(), denied);
            assert!(smallest, "case {case}: not reduced within the limits");
            let (vars, clauses) = written.clauses_of(&kept, denied);
            assert!(
                !has_model(vars, &clauses),
                "case {case}: {kept:?} hold with {} denied",
                theory.name(lit)
            );
            for dropped in &kept {
                let rest: Vec<usize> = kept.iter().copied().filter(|g| g != dropped).collect();
                let (vars, clauses) = written.clauses_of(&rest, denied);
                assert!(
                    has_model(vars, &clauses),
                    "case {case}: {} follows from {kept:?} without {dropped}",
                    theory.name(lit)
                );
            }
            reduced += 1;
            kept_in_all += kept.len();
            longest = longest.max(kept.len());
            large += usize::from(theory.claims.len() > 256);
        }
    }
    println!(
        "{reduced} consequences reduced to {kept_in_all} statements, {longest} at most; \
         {large} in theories reduced apart"
    );
    assert!(reduced > 1_000 && longest >= 12 && large > 100);
}

/// Looking around a scenario keeps what is supposed: a statement that only a scenario
/// without the supposition shows to be refused alone is not said to be needed. Here "wet"
/// gives "slippery", which is supposed false; "not both wet and slippery" is refused by a
/// scenario where the floor is slippery, and by no scenario where it is not. Reduced, the
/// set is the two statements that give "slippery" — in a theory small enough to be reduced
/// on the engine's solver, and in one large enough to be reduced apart.
#[test]
fn looking_around_keeps_what_is_supposed() {
    for padding in [0usize, 400] {
        let mut t = Theory::new();
        let (wet, slippery) = (t.claim("wet").unwrap(), t.claim("slippery").unwrap());
        let not_both = t.rule(Rule::at_most(1, [slippery, wet])).unwrap();
        let is_wet = t.known(wet).unwrap();
        let gives = t.rule(Rule::when([wet]).then([slippery])).unwrap();
        // Claims that have nothing to do with it, to make the theory a large one.
        let others: Vec<Lit> = (0..padding)
            .map(|i| t.claim(&format!("other{i}")).unwrap())
            .collect();
        for pair in others.windows(2) {
            t.rule(Rule::when([pair[0]]).then([pair[1]])).unwrap();
        }
        let set = vec![not_both.index(), is_wet.index(), gives.index()];
        let mut engine = engine::Engine::new(&t, Limits::DEFAULT);
        let before = engine.checks_left();
        let (kept, smallest) = engine.reduce(set, Some(!slippery));
        assert_eq!(
            (kept, smallest),
            (vec![is_wet.index(), gives.index()], true),
            "{padding} claims beside"
        );
        // The statements read to look around are counted with the checks of the call.
        assert!(engine.checks_left() < before, "{padding} claims beside");
    }
}

/// The same for a reason: a ground is told needed only on a scenario where the target is
/// false. "Dry" follows from two rules, and a third could stand in for the second: that one
/// is not needed, though a scenario where the floor is dry has it refused alone.
#[test]
fn a_ground_is_needed_only_where_the_target_fails() {
    let mut t = Theory::new();
    let (dry, covered) = (t.claim("dry").unwrap(), t.claim("covered").unwrap());
    // Dry or not covered; exactly one of dry and covered; dry or covered.
    let first = t.rule(Rule::any([dry, !covered])).unwrap();
    let second = t.rule(Rule::exactly(1, [dry, covered])).unwrap();
    let third = t.rule(Rule::any([dry, covered])).unwrap();
    let query = Query {
        why: vec![dry],
        repairs: 1,
        consequences: false,
    };
    let answer = t.resolve(&query, Limits::DEFAULT);
    assert_eq!(answer.status(), Status::Consistent);
    let reason = &answer.why[0];
    let told: Vec<(usize, Option<bool>)> = reason
        .from
        .iter()
        .map(|g| (g.item.index(), g.needed))
        .collect();
    // Whichever of the two stands with the first, the first alone is needed.
    assert!(
        told == [(first.index(), Some(true)), (second.index(), Some(false))]
            || told == [(first.index(), Some(true)), (third.index(), Some(false))],
        "{told:?}"
    );
    // And the reason given is the one that goes through the rule a dry floor can refuse.
    assert_eq!(told[1].0, second.index(), "{told:?}");
}
/// One corner of a world that moves: a chain of claims, a few things said of it, sometimes a
/// choice, sometimes a rule that ties it to another corner.
#[cfg(feature = "harness")]
#[derive(Clone, Debug)]
struct Corner {
    id: usize,
    links: usize,
    known: bool,
    refuted: bool,
    assumed: Vec<(usize, u32)>,
    values: usize,
    tied_to: Option<usize>,
}

#[cfg(feature = "harness")]
fn world(corners: &[Corner]) -> Theory {
    let mut t = Theory::new();
    let there: BTreeSet<usize> = corners.iter().map(|c| c.id).collect();
    for c in corners {
        let links: Vec<Lit> = (0..c.links)
            .map(|i| t.claim(&format!("p{}c{i}", c.id)).unwrap())
            .collect();
        for pair in links.windows(2) {
            t.rule(Rule::when([pair[0]]).then([pair[1]])).unwrap();
        }
        if c.known {
            t.known(links[0]).unwrap();
        }
        if c.refuted {
            t.known(!links[c.links - 1]).unwrap();
        }
        for &(at, trust) in &c.assumed {
            t.assume(links[at % c.links], trust).unwrap();
        }
        if c.values > 0 {
            let name = format!("k{}", c.id);
            let values: Vec<String> = (0..c.values).map(|v| format!("v{v}")).collect();
            t.choice(&name, &values).unwrap();
            let last = t.pick(&name, &values[c.values - 1]).unwrap();
            t.rule(Rule::when([links[0]]).then([last])).unwrap();
            t.assume(t.pick(&name, "v0").unwrap(), 2).unwrap();
        }
        if let Some(other) = c.tied_to.filter(|to| *to != c.id && there.contains(to)) {
            let far = t.claim(&format!("p{other}c0")).unwrap();
            t.rule(Rule::any([!links[0], far])).unwrap();
        }
    }
    t
}

#[cfg(feature = "harness")]
fn corner(rng: &mut Rng, id: usize) -> Corner {
    Corner {
        id,
        links: 2 + rng.below(4) as usize,
        known: rng.below(2) == 0,
        refuted: rng.below(4) == 0,
        assumed: (0..rng.below(3))
            .map(|_| (rng.below(6) as usize, 1 + rng.below(4) as u32))
            .collect(),
        values: [0, 0, 2, 3][rng.below(4) as usize],
        tied_to: None,
    }
}

/// Over a host that moves a little between two calls, the rest is followed part by part:
/// every answer is the one a tool made for that very theory gives, having read all of it,
/// and only the parts that changed are read.
#[cfg(feature = "harness")]
#[test]
fn the_rest_of_a_host_that_moves_is_followed_part_by_part() {
    use std::cell::RefCell;
    use std::rc::Rc;
    let read = || super::tool::PARTS_READ.with(|read| read.get());
    let mut rng = Rng(0x011f_e0fa_4057);
    let (mut steps, mut torn_seen, mut most_read, mut carried) = (0, 0u64, 0, 0usize);
    for _ in 0..12 {
        let mut next = 30usize;
        let corners: Vec<Corner> = (0..next).map(|id| corner(&mut rng, id)).collect();
        let moving = Rc::new(RefCell::new(corners));
        let seen = moving.clone();
        let live = ResolveTool::over_live(move || world(&seen.borrow()));
        let ask = |rng: &mut Rng, corners: &[Corner]| {
            let about = &corners[rng.below(corners.len() as u64) as usize];
            match rng.below(3) {
                0 => json!({"why": [format!("p{}c0", about.id)]}),
                1 => json!({"known": [format!("p{}c{}", about.id, about.links - 1)]}),
                _ => json!({"assumed": [{"claim": format!("!p{}c0", about.id), "trust": 2}],
                            "repairs": 2}),
            }
        };
        // The first theory: nothing came before, the rest is not looked into.
        let call = ask(&mut rng, &moving.borrow());
        let first = live.run(&call);
        assert_eq!(
            scope_of(&first).map(|scope| scope["rest"].clone()),
            Some(json!("unexamined")),
            "{}",
            first.text
        );
        for step in 0..40 {
            // What moved: one corner or two, or nothing at all.
            let moved = {
                let mut corners = moving.borrow_mut();
                let at = rng.below(corners.len() as u64) as usize;
                match rng.below(8) {
                    0 => {
                        corners[at].refuted = !corners[at].refuted;
                        1
                    }
                    1 => {
                        corners[at].known = !corners[at].known;
                        1
                    }
                    2 => {
                        let said = (rng.below(6) as usize, 1 + rng.below(4) as u32);
                        corners[at].assumed.push(said);
                        1
                    }
                    3 => {
                        // Tied to another corner, or untied: two parts become one, or one two.
                        let to = corners[rng.below(corners.len() as u64) as usize].id;
                        corners[at].tied_to = match corners[at].tied_to {
                            None => Some(to),
                            Some(_) => None,
                        };
                        2
                    }
                    4 => {
                        // A corner goes: the ranks of all that follow change, not their words.
                        if corners.len() > 20 {
                            corners.remove(at);
                        }
                        // Corners tied to the one that went are no longer tied.
                        4
                    }
                    5 => {
                        corners.insert(at, corner(&mut rng, next));
                        next += 1;
                        1
                    }
                    6 => {
                        // Another order: a part made of corners tied together has its
                        // statements in another order, and is read again; the others are
                        // the same words at other ranks.
                        corners.swap(0, at);
                        2
                    }
                    _ => 0,
                }
            };
            let call = ask(&mut rng, &moving.borrow());
            let before = read();
            let followed = live.run(&call);
            let cost = read() - before;
            let afresh = ResolveTool::over(world(&moving.borrow())).run(&call);
            assert_eq!(followed.text, afresh.text, "step {step}, {call}");
            assert_eq!(
                followed.structured, afresh.structured,
                "step {step}, {call}"
            );
            let scope = scope_of(&followed);
            if let Some(scope) = &scope {
                torn_seen += scope["torn"].as_u64().unwrap_or(0);
            }
            let parts = super::focus::Parts::of(&world(&moving.borrow()))
                .stated()
                .count();
            if step == 0 {
                // Most of the theory before is still there: all of it is read, once.
                assert!(cost <= parts, "step {step}: {cost} parts read of {parts}");
            } else {
                // A corner is four parts at most. Left to itself, its chain and its choice
                // are one. With its first claim known or its last known false, every
                // claim of the chain is certain and the chain is of no part: what is left
                // is its choice, what is assumed of one or two of its claims, and, with
                // both, the rule where what follows from the first meets what follows
                // from the last.
                assert!(
                    cost <= 4 * moved,
                    "step {step}: {cost} parts read, {moved} corners moved"
                );
                carried += parts - cost;
            }
            most_read = most_read.max(if step == 0 { 0 } else { cost });
            steps += 1;
        }
    }
    println!(
        "{steps} theories followed: at most {most_read} parts read for one, {carried} carried \
         over, {torn_seen} torn parts told"
    );
    assert!(most_read >= 2 && torn_seen > 500 && carried > 10_000);
}

/// A part of one theory is a part of another only word for word. Each line below changes one
/// thing in a part of five claims and a choice, and the part is then another part; what
/// surrounds it, the ranks and the names of its rules, change nothing.
#[cfg(feature = "harness")]
#[test]
fn a_part_is_the_same_only_word_for_word() {
    use super::focus::Parts;
    #[derive(Clone, Copy, PartialEq, Debug)]
    enum Change {
        Nothing,
        Elsewhere,
        Sign,
        Name,
        Value,
        Trust,
        RuleTrust,
        Least,
        Most,
        AnyOfThen,
        Condition,
        Then,
        Shorter,
        NeverForAny,
        OneMore,
        OneLess,
        Order,
        OwnOrder,
        Values,
    }
    use Change::*;
    let build = |change: Change| {
        let mut t = Theory::new();
        let is = |what: Change| change == what;
        if is(Elsewhere) {
            // Another part before it, and a rule that takes the first rank.
            let (far, away) = (t.claim("far").unwrap(), t.claim("away").unwrap());
            t.rule(Rule::when([far]).then([away])).unwrap();
            t.known(far).unwrap();
        }
        let a: Vec<Lit> = ["a0", "a1", "a2", "a3", if is(Name) { "b4" } else { "a4" }]
            .iter()
            .map(|name| t.claim(name).unwrap())
            .collect();
        let values: &[&str] = if is(Values) {
            &["red", "green", "blue"]
        } else {
            &["red", "green"]
        };
        t.choice("colour", values).unwrap();
        // A choice that only its own rule speaks of: a part of its own.
        t.choice(
            "alone",
            if is(Values) {
                &["x", "y", "z"]
            } else {
                &["x", "y"]
            },
        )
        .unwrap();
        let red = t
            .pick("colour", if is(Value) { "green" } else { "red" })
            .unwrap();
        let mut said = vec![];
        said.push((if is(Sign) { !a[0] } else { a[0] }, None));
        if !is(OwnOrder) {
            said.push((a[1], Some(if is(Trust) { 3 } else { 2 })));
        }
        if is(Order) {
            said.swap(0, 1);
        }
        for (lit, trust) in said {
            match trust {
                None => t.known(lit).unwrap(),
                Some(trust) => t.assume(lit, trust).unwrap(),
            };
        }
        // Cut short, a list is another list, though all it still holds is the same.
        let then = match change {
            Then => vec![a[3], a[2]],
            Shorter => vec![a[2]],
            _ => vec![a[2], a[3]],
        };
        let rule = Rule::when(if is(Condition) {
            [a[1], a[0]]
        } else {
            [a[0], a[1]]
        });
        let rule = if is(AnyOfThen) {
            rule.then_any(then)
        } else {
            rule.then(then)
        };
        t.rule(if is(Elsewhere) {
            rule.named("the first")
        } else {
            rule
        })
        .unwrap();
        let (least, most) = (1 + usize::from(is(Least)), 2 + usize::from(is(Most)));
        t.rule(Rule::between(least, most, [a[2], a[3], a[4]]))
            .unwrap();
        let pair = [!a[4], red];
        let rule = if is(NeverForAny) {
            Rule::never(pair)
        } else {
            Rule::any(pair)
        };
        t.rule(rule.trusted(if is(RuleTrust) { 1 } else { 4 }))
            .unwrap();
        if is(OneMore) {
            t.known(a[3]).unwrap();
        }
        if is(OwnOrder) {
            t.assume(a[1], 2).unwrap();
        }
        t
    };
    let before = build(Nothing);
    let cut = Parts::of(&before);
    let part_of = |t: &Theory, parts: &Parts, name: &str| {
        let asked = asked(&json!({"why": [name]}));
        let named = parts.named(t, &asked, &asked);
        assert_eq!(named.len(), 1, "{name}");
        *named.first().unwrap()
    };
    // The first claim is held as known and is of a part of its own: the part is that of
    // the second, read with what holds the first.
    let (main, alone) = (
        part_of(&before, &cut, "a1"),
        part_of(&before, &cut, "alone=x"),
    );
    for change in [
        Nothing,
        Elsewhere,
        Sign,
        Name,
        Value,
        Trust,
        RuleTrust,
        Least,
        Most,
        AnyOfThen,
        Shorter,
        Condition,
        Then,
        NeverForAny,
        OneMore,
        Order,
        OwnOrder,
        Values,
    ] {
        let now = build(change);
        let parts = Parts::of(&now);
        let found = parts.same_in(&now, part_of(&now, &parts, "a1"), &cut, &before);
        // Where the statement that holds the first claim stands is no matter: a part is
        // read with what is certain, whatever holds it so.
        let expected = matches!(change, Nothing | Elsewhere | Order).then_some(main);
        assert_eq!(found, expected, "{change:?}");
        // The choice nothing else speaks of is the same until its values change.
        let found = parts.same_in(&now, part_of(&now, &parts, "alone=x"), &cut, &before);
        assert_eq!(
            found,
            (change != Values).then_some(alone),
            "{change:?}, the choice alone"
        );
    }
    // One statement less: the theory with one more, seen from the one without.
    let longer = build(OneMore);
    let parts = Parts::of(&longer);
    let there = part_of(&longer, &parts, "a1");
    assert_eq!(
        cut.same_in(&before, main, &parts, &longer),
        None,
        "{OneLess:?}"
    );
    assert_eq!(parts.same_in(&longer, there, &parts, &longer), Some(there));
}

/// A part the limits did not settle is not tried again at every move of the host: while it
/// stays word for word the same, it stays what it was, unsettled, and only what changed is
/// read. Under other names it is another part, and is read.
#[cfg(feature = "harness")]
#[test]
fn an_unsettled_part_is_carried_as_unsettled() {
    use std::cell::RefCell;
    use std::rc::Rc;
    let read = || super::tool::PARTS_READ.with(|read| read.get());
    // The door and the lamp, and a part that has a scenario three decisions do not find.
    let build = |lamp_known: bool, prefix: &str| {
        let mut t = door_and_lamp();
        if lamp_known {
            let lamp = t.lit("lamp").unwrap();
            t.known(lamp).unwrap();
        }
        let xs: Vec<Lit> = (0..60)
            .map(|i| t.claim(&format!("{prefix}{i}")).unwrap())
            .collect();
        for pair in xs.windows(2) {
            t.rule(Rule::any(pair.to_vec())).unwrap();
        }
        for seven in xs.chunks(7) {
            t.rule(Rule::at_most(4, seven.to_vec())).unwrap();
        }
        t
    };
    let state = Rc::new(RefCell::new((false, "x")));
    let seen = state.clone();
    let mut small = Limits::DEFAULT;
    small.search.conflicts = 1;
    small.search.decisions = 3;
    let live = ResolveTool::over_live(move || {
        let (lamp_known, prefix) = *seen.borrow();
        build(lamp_known, prefix)
    })
    .with_limits(small);
    let call = json!({"why": ["door"]});
    let unsettled = |answer: &this_harness::Outcome| {
        let scope = scope_of(answer).expect("a scope");
        (scope["rest"].clone(), scope["unsettled"].clone())
    };
    live.run(&call);
    // The same theory again: read, two parts (the lamp's and the hard one), one of them
    // left unsettled. The key is held as known and the door follows from it by a firm
    // rule: both are certain, and there is nothing to read of them.
    let before = read();
    let again = live.run(&call);
    assert_eq!(
        unsettled(&again),
        (json!("unsettled"), json!(1)),
        "{}",
        again.text
    );
    assert_eq!(read() - before, 2);
    // The lamp is now held as known, and assumed as before: what assumes it is a part of
    // its own, and the light, which follows for certain, is none. That part is read, the
    // unsettled part is not tried again.
    state.borrow_mut().0 = true;
    let before = read();
    let moved = live.run(&call);
    assert_eq!(
        unsettled(&moved),
        (json!("unsettled"), json!(1)),
        "{}",
        moved.text
    );
    assert_eq!(read() - before, 1);
    // Under other names the hard part is another part: it is read, and left unsettled.
    state.borrow_mut().1 = "y";
    let before = read();
    let renamed = live.run(&call);
    assert_eq!(
        unsettled(&renamed),
        (json!("unsettled"), json!(1)),
        "{}",
        renamed.text
    );
    assert_eq!(read() - before, 1);

    // Limits that do not let several parts be read in one go: the part that changed is
    // read on its own all the same. Here the lamp, known, and its light known false.
    let torn = |light_off: bool| {
        let mut t = door_and_lamp();
        let (lamp, light) = (t.lit("lamp").unwrap(), t.lit("light").unwrap());
        t.known(lamp).unwrap();
        if light_off {
            t.known(!light).unwrap();
        }
        t
    };
    let off = Rc::new(RefCell::new(false));
    let seen = off.clone();
    let mut blind = Limits::DEFAULT;
    blind.checks = 10;
    let live = ResolveTool::over_live(move || torn(*seen.borrow())).with_limits(blind);
    live.run(&call);
    let held = live.run(&call);
    assert_eq!(
        scope_of(&held).expect("a scope")["torn"],
        json!(0),
        "{}",
        held.text
    );
    *off.borrow_mut() = true;
    let moved = live.run(&call);
    assert_eq!(
        scope_of(&moved).expect("a scope")["torn"],
        json!(1),
        "{}",
        moved.text
    );
}

/// A host that is another one at every call is not followed: nothing is read, and the
/// answer says the rest was not looked into. Once the same theory has come twice, it is.
#[cfg(feature = "harness")]
#[test]
fn a_host_that_is_another_one_each_time_is_left_alone() {
    use std::cell::{Cell, RefCell};
    use std::rc::Rc;
    let read = || super::tool::PARTS_READ.with(|read| read.get());
    let mut rng = Rng(0x00a0_74e2_000e);
    let turn = Rc::new(Cell::new(0usize));
    let corners: Vec<Corner> = (0..20).map(|id| corner(&mut rng, id)).collect();
    let shape = Rc::new(RefCell::new(corners));
    let (at, now) = (turn.clone(), shape.clone());
    // Every corner under another name at each turn.
    let live = ResolveTool::over_live(move || {
        let mut corners = now.borrow().clone();
        for c in &mut corners {
            c.id += 1_000 * at.get();
        }
        world(&corners)
    });
    let compared = || super::tool::PARTS_COMPARED.with(|compared| compared.get());
    for round in 0..5 {
        turn.set(round);
        let (before, looked_at) = (read(), compared());
        let answer = live.run(&json!({"why": [format!("p{}c0", 1_000 * round)]}));
        let scope = scope_of(&answer).expect("a scope");
        assert_eq!(scope["rest"], json!("unexamined"), "{}", answer.text);
        assert_eq!(read(), before, "round {round}");
        // And it is not compared to the end: once more than half of its parts are not
        // those of the theory before, it is another host.
        let parts = super::focus::Parts::of(&world(&shape.borrow()))
            .stated()
            .count();
        assert!(parts > 20, "{parts} parts");
        let expected = if round == 0 { 0 } else { parts / 2 + 1 };
        assert_eq!(compared() - looked_at, expected, "round {round}");
    }
    let parts = super::focus::Parts::of(&world(&shape.borrow()))
        .stated()
        .count();
    // The same theory a second time: it is read, and from then on followed, even when
    // every part of it changes at once.
    let call = json!({"why": [format!("p{}c0", 1_000 * 4)]});
    let before = read();
    let again = live.run(&call);
    assert_ne!(
        scope_of(&again).expect("a scope")["rest"],
        json!("unexamined")
    );
    assert_eq!(read() - before, parts);
    turn.set(5);
    let call = json!({"why": ["p5000c0"]});
    let before = read();
    let moved = live.run(&call);
    assert_eq!(read() - before, parts);
    let corners: Vec<Corner> = shape
        .borrow()
        .iter()
        .map(|c| Corner {
            id: c.id + 5_000,
            ..c.clone()
        })
        .collect();
    let afresh = ResolveTool::over(world(&corners)).run(&call);
    assert_eq!(moved.text, afresh.text);
}

/// What following a host that moves costs, against reading all of it at each move: a host
/// of parts of ten claims, one part of which changes between two calls. Times include the
/// call itself; the host builds its theory outside them.
#[cfg(feature = "harness")]
#[test]
#[ignore = "measures time; run by hand"]
fn live_scale() {
    use std::cell::Cell;
    use std::rc::Rc;
    use std::time::Instant;
    let read = || super::tool::PARTS_READ.with(|read| read.get());
    for n in [10_000usize, 100_000] {
        // Six theories: the same host, with one part or another torn.
        let build = |torn: usize| {
            let mut t = Theory::new();
            let lits: Vec<Lit> = (0..n).map(|i| t.claim(&format!("c{i}")).unwrap()).collect();
            for i in 0..n {
                if (i + 1) % 10 != 0 {
                    t.rule(Rule::when([lits[i]]).then([lits[i + 1]])).unwrap();
                }
                if i % 7 == 0 {
                    t.assume(lits[i], 1 + (i % 5) as u32).unwrap();
                }
                if i % 97 == 3 {
                    t.known(lits[i]).unwrap();
                }
            }
            let first = 10 * (1 + 37 * torn);
            t.known(lits[first]).unwrap();
            t.known(!lits[first + 9]).unwrap();
            t
        };
        let theories: Rc<Vec<Theory>> = Rc::new((0..6).map(build).collect());
        let turn = Rc::new(Cell::new(0usize));
        let (at, all) = (turn.clone(), theories.clone());
        let live = ResolveTool::over_live(move || all[at.get() % 6].clone());
        let call = json!({"why": ["c5"]});
        live.run(&call);
        let (mut followed, mut afresh, mut cloned) = (vec![], vec![], vec![]);
        let mut parts_read = 0;
        for round in 1..=12 {
            turn.set(round);
            let start = Instant::now();
            let theory = theories[round % 6].clone();
            cloned.push(start.elapsed().as_secs_f64() * 1e3);
            let before = read();
            let start = Instant::now();
            let answer = live.run(&call);
            followed.push(start.elapsed().as_secs_f64() * 1e3);
            if round > 1 {
                parts_read = parts_read.max(read() - before);
            }
            let start = Instant::now();
            let whole = ResolveTool::over(theory).run(&call);
            afresh.push(start.elapsed().as_secs_f64() * 1e3);
            assert_eq!(answer.text, whole.text);
            // The chain that cannot hold: where what follows from its first claim meets
            // what follows from its last. In some of the six theories, also a claim
            // assumed that the chain's last claim rules out, which is a part of its own.
            let torn = scope_of(&answer).expect("a scope")["torn"].as_u64();
            assert_eq!(torn, Some([1, 1, 2, 2, 2, 2][round % 6]));
        }
        let middle = |times: &mut Vec<f64>| {
            times.sort_by(f64::total_cmp);
            times[times.len() / 2]
        };
        let host = middle(&mut cloned);
        println!(
            "{n} claims, {} parts: a call over the host that moved {:.2} ms, of which {host:.2} \
             ms for the host to hand its theory; reading all of it {:.2} ms; at most \
             {parts_read} parts read for a move",
            super::focus::Parts::of(&theories[0]).stated().count(),
            middle(&mut followed[1..].to_vec()),
            middle(&mut afresh),
        );
    }
}

/// A garden under one sun: the sun is held as known, and every bed names it. Each bed is a
/// part of its own, read with the statement that holds the sun as known.
#[cfg(feature = "harness")]
fn garden(beds: usize, shaded: Option<usize>) -> Value {
    let mut assumed = vec![];
    let mut rules = vec![];
    for bed in 0..beds {
        assumed.push(json!({"claim": format!("sown{bed}"), "trust": 2}));
        rules.push(json!({"if": ["sun", format!("sown{bed}")], "then": [format!("grows{bed}")]}));
    }
    if let Some(bed) = shaded {
        // What is sown there cannot be, under that sun.
        rules.push(json!({"never": ["sun", format!("sown{bed}")]}));
    }
    json!({"known": ["sun"], "assumed": assumed, "rules": rules})
}

/// What firm rules give from what is held as known links nothing, however far it is and
/// however much it follows from; the answer is the whole host's all the same. Asked why of
/// such a claim, a call reads what it follows from and whatever else could give it, and
/// not what follows from it.
#[cfg(feature = "harness")]
#[test]
fn what_rules_give_links_nothing_however_far() {
    use super::focus::Parts;
    let certain = |host: &Theory| -> usize { Parts::of(host).certain().count() };
    let parse = |request: &Value| Theory::parse(request).expect("the host reads").0;
    let same_as_whole = |host: &Theory, call: &Value, keys: &[&str]| {
        let (parts, whole) = (
            ResolveTool::over(host.clone()).run(call),
            ResolveTool::over(host.clone()).whole().run(call),
        );
        let (p, w) = (
            parts.structured.clone().expect("an answer"),
            whole.structured.expect("an answer"),
        );
        for key in keys {
            assert_eq!(p[key], w[key], "{key}\n{}", parts.text);
        }
        let scope = scope_of(&parts).expect("a scope");
        (scope["read"].clone(), scope["of"].clone())
    };

    // Two hundred rules in a row from one claim held as known, and a lamp apart.
    let far = 200;
    let mut rules: Vec<Value> = (0..far)
        .map(|i| json!({"if": [format!("c{i}")], "then": [format!("c{}", i + 1)]}))
        .collect();
    rules.push(json!({"if": ["lamp"], "then": ["light"]}));
    rules.push(json!({"if": ["c100", "seed"], "then": ["tree"]}));
    let last = format!("c{far}");
    let host = parse(&json!({
        "known": ["c0"],
        "assumed": [{"claim": format!("!{last}"), "trust": 2}, {"claim": "seed", "trust": 1},
                    {"claim": "lamp", "trust": 1}],
        "rules": rules,
    }));
    assert_eq!(certain(&host), far + 1);
    // The last claim, what is assumed against it, and all it follows from: the claim held
    // as known and two hundred rules. Not the seed half way, nor the lamp.
    let all = ["status", "conflict", "repairs", "why"];
    let read = same_as_whole(&host, &json!({"why": [last]}), &all);
    assert_eq!(read, (json!(far + 2), json!(far + 6)));
    // Half way: the seed that needs it is read, and not what follows from there.
    let read = |call: Value| {
        let answer = ResolveTool::over(host.clone()).run(&call);
        (scope_of(&answer).expect("a scope"), answer.text)
    };
    let (scope, text) = read(json!({"why": ["c100"]}));
    assert_eq!((&scope["read"], &scope["torn"]), (&json!(103), &json!(1)));
    assert!(text.starts_with("CONSISTENT") && text.contains("WHY c100: FOLLOWS, certain"));
    // The claim that is stated is asked about with what it gives by itself, and no more.
    let (scope, _) = read(json!({"why": ["c0"]}));
    assert_eq!(scope["read"], json!(1));

    // A claim that a rule gives from thirty held as known, and that a second gives from
    // one of them: certain by the first, and what is asked of it brings the second. What
    // is assumed against y, which follows from it, is not what is asked.
    let known: Vec<String> = (0..30).map(|i| format!("k{i}")).collect();
    let host = parse(&json!({
        "known": known.clone(),
        "assumed": [{"claim": "!y", "trust": 2}, {"claim": "lamp", "trust": 1}],
        "rules": [{"if": known, "then": ["x"]}, {"if": ["x"], "then": ["y"]},
                  {"if": ["k0"], "then": ["x"]}],
    }));
    assert_eq!(certain(&host), 32);
    let read = same_as_whole(&host, &json!({"why": ["x"]}), &["why"]);
    assert_eq!(read, (json!(32), json!(35)));
    // Asked of y, the second rule is not read: the answer does not say that the thirty
    // are needed, nor that they are not.
    let answer = ResolveTool::over(host).run(&json!({"why": ["y"]}));
    let scope = scope_of(&answer).expect("a scope");
    assert_eq!(
        (&scope["read"], &scope["known_named_elsewhere"]),
        (&json!(33), &json!(1)),
        "{}",
        answer.text
    );
    let not_looked_into = "gives a claim held for certain: whether the rest of the host gives \
                           that claim as well was not looked into";
    assert_eq!(
        answer.text.matches(not_looked_into).count(),
        31,
        "{}",
        answer.text
    );
}

/// A rule that gives several claims is read, for one of them, with the names of the others;
/// one that what is certain breaks gives nothing, and does not hold where it is and
/// nowhere else.
#[cfg(feature = "harness")]
#[test]
fn a_rule_that_gives_several_claims_is_read_for_each() {
    use super::focus::Parts;
    let host = |rule: Value| {
        Theory::parse(&json!({
            "known": ["k"],
            "assumed": [{"claim": "!a", "trust": 2}, {"claim": "x", "trust": 3},
                        {"claim": "lamp", "trust": 1}],
            "rules": [rule, {"if": ["x", "a"], "then": ["y"]},
                      {"if": ["lamp"], "then": ["light"]}],
        }))
        .expect("the host reads")
        .0
    };
    let every_part_reads = |host: &Theory| {
        let parts = Parts::of(host);
        let read = |part| parts.take(host, &BTreeSet::from([part])).is_some();
        assert!(parts.stated().all(read));
        parts.certain().count()
    };
    let both = host(json!({"if": ["k"], "then": ["a", "b"]}));
    assert_eq!(every_part_reads(&both), 3);
    let read = |host: &Theory, call: Value| {
        let answer = ResolveTool::over(host.clone()).run(&call);
        let scope = scope_of(&answer).expect("a call that names a part reads that part");
        (answer, scope["read"].clone(), scope["torn"].clone())
    };
    // y: what is assumed of x, its rule, and what a follows from, a rule that names b.
    let (answer, statements, torn) = read(&both, json!({"why": ["y"]}));
    assert_eq!((statements, torn), (json!(4), json!(1)), "{}", answer.text);
    assert!(
        answer
            .text
            .contains("WHY y: FOLLOWS, once the assumptions hold")
    );
    // The audit shows the one part that does not hold, and names nothing it did not show.
    let audit = both.audit(Limits::DEFAULT, 5);
    assert_eq!((audit.parts(), audit.torn(), audit.unsettled()), (3, 1, 0));
    assert_eq!(audit.json()["shown"].as_array().map(Vec::len), Some(1));
    assert!(!audit.text().contains("NOT SHOWN"), "{}", audit.text());

    // It asks a and not a: broken whatever is, it gives neither, and is one part that does
    // not hold, with what is said of a.
    let broken = host(json!({"if": ["k"], "then": ["a", "!a", "b"]}));
    assert_eq!(every_part_reads(&broken), 1);
    let audit = broken.audit(Limits::DEFAULT, 5);
    assert_eq!((audit.parts(), audit.torn()), (2, 1), "{}", audit.text());
    let (answer, statements, torn) = read(&broken, json!({"why": ["light"]}));
    assert_eq!((statements, torn), (json!(2), json!(1)), "{}", answer.text);
}

/// What the host holds as known links nothing. A call about one bed reads that bed and the
/// sun, not the garden; what it says is what the whole garden says of that bed; and of the
/// sun it says no more than it read.
#[cfg(feature = "harness")]
#[test]
fn what_is_held_as_known_links_nothing() {
    use super::focus::Parts;
    let parse = |request: &Value| Theory::parse(request).expect("the host reads").0;
    let host = parse(&garden(40, Some(7)));
    let parts = Parts::of(&host);
    // A part a bed, and the sun's own, in which there is nothing to read. The shaded bed
    // is two: under that sun nothing is sown there, for certain, so what assumes it is a
    // part of its own, and what would grow there another.
    assert_eq!(parts.stated().count(), 41);
    let tool = ResolveTool::over(host.clone());
    let call = json!({"why": ["grows3"]});
    let answer = tool.run(&call);
    let scope = scope_of(&answer).expect("a scope");
    // The bed's assumption and its rule, and that the sun is known: 3 of 82.
    assert_eq!(
        scope,
        json!({"read": 3, "of": 82, "rest": "torn", "torn": 1}),
        "{}",
        answer.text
    );
    let whole = tool.clone().whole().run(&call);
    let reason = |outcome: &this_harness::Outcome| {
        outcome.structured.as_ref().expect("an answer")["why"][0].clone()
    };
    // The shaded bed is a conflict of the whole garden; this bed follows all the same.
    assert!(whole.text.starts_with("CONFLICT"), "{}", whole.text);
    assert!(answer.text.starts_with("CONSISTENT"), "{}", answer.text);
    assert_eq!(reason(&answer)["verdict"], "follows");
    assert_eq!(reason(&answer)["level"], "expected");
    // Its grounds: the three statements read, each at its place in the host.
    let grounds: Vec<(u64, Value, Value)> = reason(&answer)["from"]
        .as_array()
        .expect("grounds")
        .iter()
        .map(|g| {
            (
                g["id"].as_u64().unwrap(),
                g["needed"].clone(),
                g["needed_elsewhere"].clone(),
            )
        })
        .collect();
    // The sun is said needed though every bed names it: they say what it gives, and
    // nothing in the garden would give the sun.
    let needed = json!(true);
    assert_eq!(
        grounds,
        [
            (0, needed.clone(), Value::Null),
            (4, needed.clone(), Value::Null),
            (44, needed, Value::Null)
        ],
        "{}",
        answer.text
    );
    assert_eq!(host.describe(ItemId(0)), "known \"sun\"");

    // A gauge gives the sun as well: read elsewhere, it is what the answer does not know.
    let mut gauged = garden(40, Some(7));
    let gauge = json!({"claim": "gauge", "trust": 2});
    gauged["assumed"]
        .as_array_mut()
        .expect("a list")
        .push(gauge);
    let rule = json!({"if": ["gauge"], "then": ["sun"]});
    gauged["rules"].as_array_mut().expect("a list").push(rule);
    let gauged = ResolveTool::over(parse(&gauged)).run(&call);
    let scope = scope_of(&gauged).expect("a scope");
    assert_eq!(
        scope,
        json!({"read": 3, "of": 84, "rest": "torn", "torn": 1, "known_named_elsewhere": 1}),
        "{}",
        gauged.text
    );
    let sun = reason(&gauged)["from"][0].clone();
    assert_eq!(
        (&sun["needed"], &sun["needed_elsewhere"]),
        (&Value::Null, &json!("unexamined"))
    );
    assert!(
        gauged.text.contains(
            "known \"sun\" [host] — held as known: whether the rest of the host gives it as \
             well was not looked into"
        ) && gauged.text.ends_with(
            "1 claim read here as known may also be given by something of the host that was \
             not read: \"why\" of such a claim reads it."
        ),
        "{}",
        gauged.text
    );

    // A garden of one bed: all that names the sun is read, and the sun is said needed.
    let alone = ResolveTool::over(parse(&garden(1, None))).run(&json!({"why": ["grows0"]}));
    assert!(scope_of(&alone).is_none(), "{}", alone.text);
    let needed: Vec<Value> = reason(&alone)["from"]
        .as_array()
        .expect("grounds")
        .iter()
        .map(|g| g["needed"].clone())
        .collect();
    assert_eq!(needed, [json!(true), json!(true), json!(true)]);

    // Asked why of the sun, the call is about all that names it: the whole garden, and
    // the answer is the whole host's to the letter.
    let asked = json!({"why": ["sun"]});
    let about_the_sun = tool.run(&asked);
    assert!(scope_of(&about_the_sun).is_none(), "{}", about_the_sun.text);
    assert_eq!(about_the_sun.text, tool.clone().whole().run(&asked).text);
    assert!(about_the_sun.text.starts_with("CONFLICT"));

    // Cited in a rule of the call, the sun is read as known and nothing else of the garden.
    let cited = json!({"rules": [{"if": ["sun"], "then": ["warm"]}], "why": ["warm"]});
    let warm = tool.run(&cited);
    let scope = scope_of(&warm).expect("a scope");
    assert_eq!(
        (&scope["read"], &scope["known_named_elsewhere"]),
        (&json!(1), &Value::Null)
    );
    assert_eq!(reason(&warm)["verdict"], "follows");
    // Stated or supposed false, it conflicts with what the host holds, and no bed is read.
    let denied = tool.run(&json!({"what_if": ["!sun"]}));
    assert!(denied.text.starts_with("CONTRADICTION"), "{}", denied.text);
    assert_eq!(scope_of(&denied).expect("a scope")["read"], json!(1));

    // The bed that cannot be is shown to the call that names it, with the sun.
    let shaded = tool.run(&json!({"why": ["sown7"], "repairs": 2}));
    assert!(shaded.text.starts_with("CONFLICT"), "{}", shaded.text);
    let conflict: Vec<u64> = shaded.structured.as_ref().expect("an answer")["conflict"]["items"]
        .as_array()
        .expect("statements")
        .iter()
        .map(|item| item["id"].as_u64().unwrap())
        .collect();
    assert_eq!(conflict, [0, 8, 81], "{}", shaded.text);
    assert_eq!(scope_of(&shaded).expect("a scope")["rest"], "holds");
}

/// Held as known both ways, a claim is the same in no scenario: it links what names it, as
/// any other claim, and the call that names one of them is shown the contradiction.
#[cfg(feature = "harness")]
#[test]
fn a_claim_held_both_ways_still_links() {
    use super::focus::Parts;
    let mut request = garden(3, None);
    request["known"] = json!(["sun", "!sun"]);
    let host = Theory::parse(&request).expect("the host reads").0;
    assert_eq!(Parts::of(&host).stated().count(), 1);
    let answer = ResolveTool::over(host).run(&json!({"why": ["grows1"]}));
    assert!(scope_of(&answer).is_none(), "{}", answer.text);
    assert!(answer.text.starts_with("CONTRADICTION"), "{}", answer.text);
}

/// What else gives a claim held as known is not read with a part that only cites the
/// claim. The whole host may then explain a conflict by that detour, and say that the
/// statement holding the claim as known is not needed; the part shows the conflict that
/// rests on that statement, and does not say whether it is needed. Both are conflicts of
/// the host, checked here with the solver alone; status and repairs are the same.
#[cfg(feature = "harness")]
#[test]
fn a_part_cites_what_is_known_and_not_what_else_gives_it() {
    use crate::cdcl_open::{Budget, Options, Witness, solve};
    let ample = Budget {
        conflicts: 100_000,
        decisions: 1_000_000,
        propagations: 100_000_000,
        steps: 1_000_000_000,
    };
    let has_model =
        |vars: usize, clauses: &[Vec<i32>]| match solve(vars, clauses, ample, Options::default())
            .expect("it loads")
            .witness
        {
            Witness::Model(_) => true,
            Witness::Refuted { .. } => false,
            Witness::Unknown => panic!("a handful of statements, undecided"),
        };
    // The well is known to be dry, and the gauge, assumed, says so too. Elsewhere, a pump
    // that runs only on a well that is not dry.
    let mut host = Theory::new();
    let (gauge, dry) = (host.claim("gauge").unwrap(), host.claim("dry").unwrap());
    let pump = host.claim("pump").unwrap();
    let assumed_gauge = host.assume(gauge, 3).unwrap();
    let says_so = host.implies(gauge, dry).unwrap();
    let known_dry = host.known(dry).unwrap();
    let no_pump = host.excludes(pump, dry).unwrap();
    let tool = ResolveTool::over(host.clone());
    let call = json!({"assumed": [{"claim": "pump", "trust": 1}], "why": ["!pump"], "repairs": 2});
    let (part, whole) = (tool.run(&call), tool.clone().whole().run(&call));
    let json = |outcome: &this_harness::Outcome| outcome.structured.clone().expect("an answer");
    let (p, w) = (json(&part), json(&whole));
    // The pump's part: its rule, and that the well is dry. The gauge is not read.
    let scope = scope_of(&part).expect("a scope");
    assert_eq!(
        (&scope["read"], &scope["of"]),
        (&json!(2), &json!(4)),
        "{}",
        part.text
    );
    for key in ["status", "repairs", "cheapest_proved", "no_other_repair"] {
        assert_eq!(p[key], w[key], "{key}");
    }
    assert_eq!(p["status"], "conflict");
    let ids = |items: &Value| -> Vec<usize> {
        let items = items.as_array().expect("statements").iter();
        items.map(|i| i["id"].as_u64().unwrap() as usize).collect()
    };
    // The call's assumption is the fifth statement of the host's theory with the call.
    let supposed = 4;
    let (shown, detour) = (ids(&p["conflict"]["items"]), ids(&w["conflict"]["items"]));
    assert_eq!(
        shown,
        [known_dry.index(), no_pump.index(), supposed],
        "{}",
        part.text
    );
    assert_eq!(
        detour,
        [
            assumed_gauge.index(),
            says_so.index(),
            no_pump.index(),
            supposed
        ],
        "{}",
        whole.text
    );
    // Each is a conflict of the whole host with the call, and needs each of its statements.
    let full = {
        let mut full = host.clone();
        full.begin_guarded_call();
        full.extend(&call).expect("the host takes the call");
        full
    };
    let written = engine::Engine::new(&full, Limits::DEFAULT);
    for set in [&shown, &detour] {
        let (vars, clauses) = written.clauses_of(set, None);
        assert!(!has_model(vars, &clauses), "{set:?} hold together");
        for dropped in set {
            let rest: Vec<usize> = set.iter().copied().filter(|g| g != dropped).collect();
            let (vars, clauses) = written.clauses_of(&rest, None);
            assert!(has_model(vars, &clauses), "{set:?} without {dropped}");
        }
    }
    // Why the pump cannot run, for certain: the same grounds for both. What is only
    // assumed gives nothing for certain, so the whole host says the dry well is needed;
    // the part, which did not read what else names it, does not say.
    let grounds = |answer: &Value| -> Vec<(usize, Value)> {
        let from = answer["why"][0]["from"].as_array().expect("grounds").iter();
        from.map(|g| (g["id"].as_u64().unwrap() as usize, g["needed"].clone()))
            .collect()
    };
    for answer in [&p, &w] {
        assert_eq!(answer["why"][0]["verdict"], "follows");
        assert_eq!(answer["why"][0]["level"], "certain");
    }
    assert_eq!(
        grounds(&w),
        [
            (known_dry.index(), json!(true)),
            (no_pump.index(), json!(true))
        ],
        "{}",
        whole.text
    );
    assert_eq!(
        grounds(&p),
        [
            (known_dry.index(), Value::Null),
            (no_pump.index(), json!(true))
        ],
        "{}",
        part.text
    );
    assert_eq!(p["why"][0]["from"][0]["needed_elsewhere"], "unexamined");

    // And it is right not to say: here two firm rules of another part give the dry well
    // as well, whatever the level. The whole host says "not needed"; the part, "needed"
    // on what it read alone, says neither.
    let mut firm = Theory::new();
    let (dry, pump) = (firm.claim("dry").unwrap(), firm.claim("pump").unwrap());
    let rain = firm.claim("rain").unwrap();
    let known_dry = firm.known(dry).unwrap();
    let no_pump = firm.excludes(pump, dry).unwrap();
    firm.rule(Rule::any([dry, rain])).unwrap();
    firm.rule(Rule::any([dry, !rain])).unwrap();
    let tool = ResolveTool::over(firm);
    let call = json!({"why": ["!pump"]});
    let (part, whole) = (tool.run(&call), tool.clone().whole().run(&call));
    let (p, w) = (json(&part), json(&whole));
    assert_eq!(
        scope_of(&part).expect("a scope")["read"],
        json!(2),
        "{}",
        part.text
    );
    assert_eq!(
        grounds(&w),
        [
            (known_dry.index(), json!(false)),
            (no_pump.index(), json!(true))
        ],
        "{}",
        whole.text
    );
    assert_eq!(
        grounds(&p),
        [
            (known_dry.index(), Value::Null),
            (no_pump.index(), json!(true))
        ],
        "{}",
        part.text
    );
    // Asked why of the dry well itself, the call reads all that names it, and says it.
    let asked = tool.run(&json!({"why": ["!pump", "dry"]}));
    assert!(scope_of(&asked).is_none(), "{}", asked.text);
    assert_eq!(grounds(&json(&asked)), grounds(&w), "{}", asked.text);
}

/// A part that goes against what is certain tears no other. Parts share nothing but the
/// claims that are certain, and those are set first, each as what it is, where the parts
/// are judged together: what one part says of such a claim then reaches no other. Here
/// the rule that gives a claim says it twice, and the propagation that judges the parts
/// does not find by itself what the cut has settled; without what is certain set first,
/// what is assumed against one claim would make another part out not to hold.
#[test]
fn a_part_against_what_is_certain_tears_no_other() {
    use super::focus::Parts;
    let request = json!({
        "known": ["seen"],
        "assumed": [{"claim": "!open", "trust": 2}, {"claim": "!lit", "trust": 2}],
        "rules": [
            // Seen, so not wet; not wet, so open: both for certain.
            {"any": ["!seen", "!wet", "!wet"]},
            {"never": ["!open", "!wet"]},
            // Lit or not wet: it holds as things are, whatever is assumed of the light.
            {"never": ["!lit", "wet"]},
        ],
    });
    let host = Theory::parse(&request).expect("the host reads").0;
    let parts = Parts::of(&host);
    let certain: BTreeSet<(String, bool)> = parts
        .certain()
        .map(|(claim, holds)| (host.claims[claim as usize].clone(), holds))
        .collect();
    let expected = [("seen", true), ("wet", false), ("open", true)];
    assert_eq!(
        certain,
        expected
            .map(|(name, holds)| (name.to_string(), holds))
            .into()
    );
    // What is assumed of the door, against what is certain; and what is said of the light.
    let part_of = parts.part_of_items(&host);
    let (door, light) = (part_of[1].expect("a part"), part_of[2].expect("a part"));
    assert_eq!(
        parts.stated().collect::<BTreeSet<u32>>(),
        [door, light].into()
    );
    assert_eq!(part_of[5], Some(light));
    // Read alone, the first does not hold and the second does.
    let alone = |part: u32| {
        let reach = parts.take(&host, &BTreeSet::from([part])).expect("a part");
        reach
            .theory
            .resolve(&Query::default(), Limits::DEFAULT)
            .status()
    };
    assert_eq!(
        (alone(door), alone(light)),
        (Status::Conflict, Status::Consistent)
    );
    // And so they are found, all parts judged on one engine or these two taken together.
    for only in [None, Some(BTreeSet::from([door, light]))] {
        let judged = parts.judge(&host, only.as_ref(), Limits::DEFAULT);
        assert_eq!(judged.torn, [door].into(), "{only:?}");
        assert!(judged.open.is_empty());
    }
}

/// Parts that the same known claim refutes are each found torn, on one engine over the whole
/// host: the statement that holds the claim stays when a part is taken away, and each
/// refutation is laid on the part of its other statements. Most in one propagation; the few
/// that only a search refutes, a search each.
///
/// Three things make that hold, each tried here. The claim is also assumed false, so the
/// part of the claim itself does not hold: taken away, it leaves the statement that holds
/// the claim, or the parts refuted with it would be found to hold. A rule that rules the
/// claim out at once stands before the statement that holds it: read in that order, the
/// propagation would lay the conflict on the claim. And a part gives the claim as well, by
/// an assumption: what holds the claim comes first before the solver, or a refutation
/// would rest on that part and on the one it refutes, and be laid on neither.
#[cfg(feature = "harness")]
#[test]
fn parts_torn_by_one_known_claim_are_each_found() {
    use super::focus::Parts;
    let mut t = Theory::new();
    let sun = t.claim("sun").unwrap();
    let frost = t.claim("frost").unwrap();
    // The statements and rules of each cell, and whether it holds together; and the
    // statement by which the sun's own part does not.
    let mut cells: Vec<(std::ops::Range<usize>, bool)> = vec![];
    let mut against_the_sun = usize::MAX;
    for i in 0..600 {
        let (a, b, c) = (
            t.claim(&format!("a{i}")).unwrap(),
            t.claim(&format!("b{i}")).unwrap(),
            t.claim(&format!("c{i}")).unwrap(),
        );
        if i == 10 {
            // No sun and no a10: one clause that says the sun does not shine.
            cells.push((t.items.len()..t.items.len() + 1, false));
            t.rule(Rule::at_most(0, [sun, a])).unwrap();
            continue;
        }
        if i == 20 {
            // The gauge gives the sun as well, and is only assumed.
            let gauge = t.claim("gauge").unwrap();
            t.assume(gauge, 2).unwrap();
            t.implies(gauge, sun).unwrap();
        }
        // Stated after some of what cites them: where a fact stands must not matter.
        if i == 300 {
            t.known(sun).unwrap();
            t.known(!frost).unwrap();
            against_the_sun = t.items.len();
            t.assume(!sun, 1).unwrap();
        }
        let first = t.items.len();
        t.assume(a, 1 + (i % 4) as u32).unwrap();
        t.rule(Rule::when([a, sun]).then([b])).unwrap();
        let holds = match i % 6 {
            // Refuted in plain sight: the sun gives b, and b needs frost. No frost is
            // certain, so no b, so no a: what assumes a is what does not hold.
            1 => {
                t.rule(Rule::when([b]).then([frost])).unwrap();
                false
            }
            // Refuted only by trying: with the sun, two claims that nothing gives can be
            // neither true nor false.
            3 if i % 50 == 3 => {
                let d = t.claim(&format!("d{i}")).unwrap();
                for (c, d) in [(c, d), (!c, d), (c, !d), (!c, !d)] {
                    t.rule(Rule::any([!sun, c, d])).unwrap();
                }
                t.rule(Rule::any([b, c, frost])).unwrap();
                false
            }
            _ => {
                t.rule(Rule::any([b, c, frost])).unwrap();
                true
            }
        };
        cells.push((first..t.items.len(), holds));
    }
    let parts = Parts::of(&t);
    // A part a cell but the tenth, which is its rule alone; the gauge's; and the sun's
    // own, where it is held as known and assumed false.
    assert_eq!(parts.stated().count(), 602);
    let part_of = parts.part_of_items(&t);
    let searches = || engine::SEARCHES.with(|searches| searches.get());
    let before = searches();
    let (torn_parts, open) = engine::Engine::new(&t, Limits::DEFAULT)
        .torn_parts(&part_of, &parts.certain().collect::<Vec<_>>())
        .expect("within the limits");
    assert!(open.is_empty());
    // The sun's own part, and one part of each cell that does not hold: none of the others.
    let sun_part = part_of[against_the_sun].expect("a part");
    assert!(torn_parts.contains(&sun_part));
    for (items, holds) in &cells {
        let of = items.clone().filter_map(|at| part_of[at]);
        let found = of
            .collect::<BTreeSet<u32>>()
            .intersection(&torn_parts)
            .count();
        assert_eq!(found, usize::from(!holds), "{items:?}");
    }
    assert_eq!(torn_parts.len(), 106);
    // One search for each of the four that propagation does not show, and no other: the
    // parts that hold are seen to without one.
    assert_eq!(searches() - before, 4);
    // Each read on its own says the same, and the tool counts them for a call elsewhere.
    for part in parts.stated() {
        let reach = parts.take(&t, &BTreeSet::from([part])).expect("a part");
        let status = reach
            .theory
            .resolve(&Query::default(), Limits::DEFAULT)
            .status();
        assert_eq!(
            status != Status::Consistent,
            torn_parts.contains(&part),
            "part {part}"
        );
    }
    let answer = ResolveTool::over(t).run(&json!({"why": ["b0"]}));
    let scope = scope_of(&answer).expect("a scope");
    assert_eq!(
        (&scope["rest"], &scope["torn"]),
        (&json!("torn"), &json!(106)),
        "{}",
        answer.text
    );
}

/// What is certain stays when a part is taken away. Two parts are given here that only a
/// search refutes, the second with a claim that is certain: once the first is found and
/// taken away, the second is still read under that claim, and found. The statement that
/// holds the claim is of neither part, and is not read at all.
#[cfg(feature = "harness")]
#[test]
fn what_is_certain_stays_when_a_part_is_taken_away() {
    let mut t = Theory::new();
    let sun = t.claim("sun").unwrap();
    let (p, q) = (t.claim("p").unwrap(), t.claim("q").unwrap());
    let (r, s) = (t.claim("r").unwrap(), t.claim("s").unwrap());
    t.known(sun).unwrap();
    for (p, q) in [(p, q), (!p, q), (p, !q), (!p, !q)] {
        t.rule(Rule::any([p, q])).unwrap();
    }
    for (r, s) in [(r, s), (!r, s), (r, !s), (!r, !s)] {
        t.rule(Rule::any([!sun, r, s])).unwrap();
    }
    let mut part_of = vec![None];
    part_of.extend([Some(0); 4]);
    part_of.extend([Some(1); 4]);
    let searches = || engine::SEARCHES.with(|searches| searches.get());
    let judged = |certain: &[(u32, bool)]| {
        let before = searches();
        let found = engine::Engine::new(&t, Limits::DEFAULT)
            .torn_parts(&part_of, certain)
            .expect("within the limits");
        (found, searches() - before)
    };
    // A search for each, and none once nothing is left.
    let both = (BTreeSet::from([0, 1]), BTreeSet::new());
    assert_eq!(judged(&[(0, true)]), (both, 2));
    // Were the claim not said certain, or certain the other way, the second would hold.
    let first = (BTreeSet::from([0]), BTreeSet::new());
    assert_eq!(judged(&[]), (first.clone(), 1));
    assert_eq!(judged(&[(0, false)]), (first, 1));
}

/// Parts that change in the same move are read together, with what is lent to them: here
/// the sun comes to be assumed false where it is held as known, and in the same move a bed
/// that only a search refutes, with that sun, changes too. The part of the sun does not
/// hold; taken away, it leaves the statement that holds the sun, and the bed is still
/// found not to hold. Each answer is that of a tool made for the theory as it then is.
#[cfg(feature = "harness")]
#[test]
fn parts_that_change_together_are_read_with_what_is_lent() {
    use std::cell::Cell;
    use std::rc::Rc;
    let world = |moved: bool| {
        let mut t = Theory::new();
        let sun = t.claim("sun").unwrap();
        let (c, d) = (t.claim("c").unwrap(), t.claim("d").unwrap());
        let (door, key) = (t.claim("door").unwrap(), t.claim("key").unwrap());
        if moved {
            // Before the statement that holds it: read first, were it not lent.
            t.assume(!sun, 1).unwrap();
        }
        t.known(sun).unwrap();
        for (c, d) in [(c, d), (!c, d), (c, !d), (!c, !d)] {
            t.rule(Rule::any([!sun, c, d])).unwrap();
        }
        if moved {
            t.assume(c, 2).unwrap();
        }
        t.assume(key, 3).unwrap();
        t.implies(key, door).unwrap();
        t
    };
    let moved = Rc::new(Cell::new(false));
    let seen = moved.clone();
    let live = ResolveTool::over_live(move || world(seen.get()));
    let call = json!({"why": ["door"]});
    let torn =
        |outcome: &this_harness::Outcome| scope_of(outcome).expect("a scope")["torn"].clone();
    live.run(&call);
    // The same theory again: the rest is read, and the bed does not hold.
    assert_eq!(torn(&live.run(&call)), json!(1));
    let read = || super::tool::PARTS_READ.with(|read| read.get());
    moved.set(true);
    let before = read();
    let followed = live.run(&call);
    // The sun's part and the bed's changed, and are read; neither holds.
    assert_eq!(read() - before, 2);
    assert_eq!(torn(&followed), json!(2), "{}", followed.text);
    let afresh = ResolveTool::over(world(true)).run(&call);
    assert_eq!(followed.text, afresh.text);
    assert_eq!(followed.structured, afresh.structured);
}

/// A store where every claim rests on one fact: the fact ends the chain of edges. A call
/// about one claim reads that claim's nodes and that the fact is known; the fact's other
/// edges are not read, however many. What it says is what the whole store says of that
/// claim, read whole and cut by the tool; of the fact, it says no more than it read.
#[cfg(feature = "harness")]
#[test]
fn a_fact_many_claims_rest_on_ends_the_chain_of_edges() {
    use graph::{Graph, Link, Standing};
    let store = |beds: usize, counts: bool| {
        let mut toy = Toy {
            nodes: vec![Some(("sun".into(), Standing::Known))],
            names: vec!["sun".into()],
            edges: vec![],
            counts,
            tells: false,
            read: Default::default(),
            claimed: Default::default(),
            reaching: Default::default(),
        };
        let node = |toy: &mut Toy, name: String, standing: Standing| {
            toy.nodes.push(Some((name.clone(), standing)));
            toy.names.push(name);
            toy.nodes.len() - 1
        };
        for bed in 0..beds {
            let sown = node(&mut toy, format!("sown{bed}"), Standing::Assumed(2));
            let grows = node(&mut toy, format!("grows{bed}"), Standing::Assumed(1));
            toy.edges.push((0, sown, Link::Supports(3)));
            toy.edges.push((grows, sown, Link::Requires));
        }
        // What was seen in one bed, and can be seen again: nothing grows there.
        let bare = node(&mut toy, "bare7".into(), Standing::Known);
        toy.edges.push((bare, 2 * 7 + 2, Link::Excludes));
        // And a shade assumed over another, which that sun does not allow.
        let shade = node(&mut toy, "shade3".into(), Standing::Assumed(1));
        toy.edges.push((0, shade, Link::Excludes));
        toy.edges.push((shade, 2 * 3 + 1, Link::Requires));
        // What grows anywhere rests on the rain; in one bed, on its soil as well.
        let rain = node(&mut toy, "rain".into(), Standing::Known);
        let soil = node(&mut toy, "soil5".into(), Standing::Known);
        toy.edges
            .extend((0..beds).map(|bed| (2 * bed + 2, rain, Link::Requires)));
        toy.edges.push((2 * 5 + 2, soil, Link::Requires));
        toy
    };
    const RAIN: usize = 83;
    const SOIL: usize = 84;
    let toy = store(40, true);
    assert_eq!(
        (toy.names[81].as_str(), toy.names[82].as_str()),
        ("bare7", "shade3")
    );
    let whole = graph::theory_of(&toy, 0..toy.nodes.len()).expect("the store reads");
    let cut = ResolveTool::over(whole.clone()).cut_as_read_by_edges();
    let handing = ResolveTool::over_graph(toy.clone());
    let lines = |text: &str| -> Value {
        let kept = text
            .lines()
            .filter(|l| !l.starts_with("SCOPE") && !l.starts_with("REPAIR ORDER"));
        kept.collect::<Vec<_>>().into()
    };
    let same = |call: &Value| {
        let (expected, handed) = (cut.run(call), handing.run(call));
        assert_eq!(
            alike(&lines(&handed.text)),
            alike(&lines(&expected.text)),
            "{call}"
        );
        assert_eq!(
            alike(handed.structured.as_ref().expect("an answer")),
            alike(expected.structured.as_ref().expect("an answer")),
            "{call}"
        );
        let read =
            |outcome: &this_harness::Outcome| scope_of(outcome).map(|scope| scope["read"].clone());
        // The whole store when the tool that cut it read all of it.
        assert_eq!(
            read(&handed),
            read(&expected).or(Some(json!(whole.size()))),
            "{call}"
        );
        handed
    };
    let read_of = |toy: &Toy| std::mem::take(&mut *toy.read.borrow_mut());

    // One bed: its three claims, the five rules that name them, and that the sun and the
    // rain are known.
    read_of(&toy);
    let answer = same(&json!({"why": ["!shade3"]}));
    let scope = scope_of(&answer).expect("a scope");
    assert_eq!(scope["read"], json!(10), "{}", answer.text);
    // The rain is what the other beds could give; the sun, which gives and is not given,
    // is said needed.
    assert_eq!(scope["known_named_elsewhere"], json!(1), "{}", answer.text);
    let needed = |outcome: &this_harness::Outcome, name: &str| -> Value {
        let from = outcome.structured.as_ref().expect("an answer")["why"][0]["from"].clone();
        let grounds = from.as_array().expect("grounds");
        let ground = grounds.iter().find(|g| g["literal"] == name);
        ground.unwrap_or_else(|| panic!("{name} among {grounds:?}"))["needed"].clone()
    };
    assert_eq!(needed(&answer, "sun"), json!(true), "{}", answer.text);
    // Its three claims, their edges read once each way, and none of the sun or the rain.
    let mut edges_read = read_of(&toy);
    edges_read.sort_unstable();
    assert_eq!(edges_read, [7, 7, 8, 8, 82, 82]);

    // The bare bed: nothing reaches what was seen there, which the store says without
    // reading an edge, and it is said needed.
    let bare = same(&json!({"why": ["!grows7"]}));
    assert!(bare.text.starts_with("CONFLICT"), "{}", bare.text);
    assert_eq!(needed(&bare, "bare7"), json!(true), "{}", bare.text);
    let read = read_of(&toy);
    let facts = |read: &[usize]| [0, 81, RAIN, SOIL].map(|fact| read.contains(&fact));
    assert_eq!(facts(&read), [false; 4], "{read:?}");

    // The bed whose soil is known: one claim rests on the soil, and it is read here. The
    // answer says what the whole store would, that this claim gives the soil as well.
    // Forty rest on the rain, which is left at that.
    let fed = json!({"if": ["soil5", "grows5"], "then": ["fed"]});
    let soil = same(&json!({"rules": [fed], "why": ["fed"]}));
    assert_eq!(needed(&soil, "soil5"), json!(false), "{}", soil.text);
    let read = read_of(&toy);
    assert_eq!(facts(&read), [false, false, false, true], "{read:?}");
    let wet = json!({"if": ["rain"], "then": ["wet"]});
    let rain = same(&json!({"rules": [wet], "why": ["wet"]}));
    assert_eq!(needed(&rain, "rain"), Value::Null, "{}", rain.text);
    let unsaid =
        "known \"rain\" [host] — held as known: whether the rest of the host gives it as well";
    assert!(rain.text.contains(unsaid), "{}", rain.text);
    assert!(!read_of(&toy).contains(&RAIN));

    // A store that cannot count its edges without reading them: no fact is read where
    // it is only cited, and none is said needed there.
    let blind = store(40, false);
    let unsaid = ResolveTool::over_graph(blind.clone()).run(&json!({"why": ["!grows7"]}));
    assert_eq!(needed(&unsaid, "bare7"), Value::Null, "{}", unsaid.text);
    assert_eq!(facts(&read_of(&blind)), [false; 4]);
    // Nor where the store says nothing of how many edges reach a node.
    struct Mute(Toy);
    impl graph::Graph for Mute {
        type Node = usize;
        fn named(&self, name: &str) -> Vec<usize> {
            self.0.named(name)
        }
        fn claim(&self, node: usize) -> Option<(String, Standing)> {
            self.0.claim(node)
        }
        fn links_from(&self, node: usize) -> Vec<(usize, Link)> {
            self.0.links_from(node)
        }
        fn links_to(&self, node: usize) -> Vec<(usize, Link)> {
            self.0.links_to(node)
        }
    }
    let mute = store(40, true);
    let unsaid = ResolveTool::over_graph(Mute(mute.clone())).run(&json!({"why": ["!grows7"]}));
    assert!(unsaid.text.starts_with("CONFLICT"), "{}", unsaid.text);
    assert_eq!(needed(&unsaid, "bare7"), Value::Null, "{}", unsaid.text);
    assert_eq!(facts(&read_of(&mute)), [false; 4]);

    // Asked why of the sun, the call reads everything that names it: every bed. All of the
    // store but two things said of what grows in the bare bed, which was seen not to: that
    // it is assumed, and that it needs the rain.
    let about_the_sun = same(&json!({"why": ["sun"]}));
    assert_eq!(
        scope_of(&about_the_sun).expect("a scope")["read"],
        json!(whole.size() - 2)
    );
    assert!(read_of(&toy).contains(&0));
    // Cited by a rule of the call, the sun is read as known, alone: none of the beds is,
    // and none of its edges.
    read_of(&toy);
    let warm = same(&json!({"rules": [{"if": ["sun"], "then": ["warm"]}], "why": ["warm"]}));
    assert_eq!(scope_of(&warm).expect("a scope")["read"], json!(1));
    assert!(read_of(&toy).is_empty());
    // What the store read for a bed: its three claims, the sun and the rain.
    let bed = graph::reached(&toy, &BTreeSet::from(["grows3".to_string()]));
    assert_eq!(bed, BTreeSet::from([0, 7, 8, 82, RAIN]));
    assert!(bed.iter().all(|&node| toy.claim(node).is_some()));
}

/// A store where much rests on a claim that something seen rules out. The claim ends the
/// chain of edges as a fact does: a call about one of those that rest on it reads that one,
/// what it follows from, and nothing of the others. Asked why the claim ruled out is so,
/// it reads what rules it out; of the many that rest on it, only whether the store holds
/// one of them as known, which would then go against what is seen, and is told.
#[cfg(feature = "harness")]
#[test]
fn a_claim_ruled_out_ends_the_chain_of_edges() {
    use graph::{Link, Standing};
    const SEEN: usize = 0;
    const BASE: usize = 1;
    // Forty claims rest on the base, and one more on each of them.
    let on_base = |i: usize| 2 + 2 * i;
    let store = |held: bool| {
        let mut toy = Toy {
            nodes: vec![
                Some(("seen".into(), Standing::Known)),
                Some(("base".into(), Standing::Assumed(5))),
            ],
            names: vec!["seen".into(), "base".into()],
            edges: vec![(SEEN, BASE, Link::Excludes)],
            counts: true,
            tells: true,
            read: Default::default(),
            claimed: Default::default(),
            reaching: Default::default(),
        };
        for i in 0..40 {
            for (name, on) in [(format!("mid{i}"), BASE), (format!("top{i}"), on_base(i))] {
                // One of them is held as known, in a store that then contradicts itself.
                let standing = match held && name == "mid9" {
                    true => Standing::Known,
                    false => Standing::Assumed(2),
                };
                toy.nodes.push(Some((name.clone(), standing)));
                toy.names.push(name);
                toy.edges.push((toy.nodes.len() - 1, on, Link::Requires));
            }
        }
        toy
    };
    let taken = |log: &std::rc::Rc<std::cell::RefCell<Vec<usize>>>| -> Vec<usize> {
        let mut nodes = std::mem::take(&mut *log.borrow_mut());
        nodes.sort_unstable();
        nodes
    };
    let run = |toy: &Toy, call: &Value| {
        taken(&toy.claimed);
        taken(&toy.read);
        let handed = ResolveTool::over_graph(toy.clone()).run(call);
        let logs = (taken(&toy.claimed), taken(&toy.read));
        // What the same store says, read whole and cut by the tool.
        let whole = graph::theory_of(toy, 0..toy.nodes.len()).expect("the store reads");
        let expected = ResolveTool::over(whole).cut_as_read_by_edges().run(call);
        let answer = |outcome: &this_harness::Outcome| {
            let scope = scope_of(outcome).expect("a scope");
            let found = alike(outcome.structured.as_ref().expect("an answer"));
            (found, scope["read"].clone())
        };
        assert_eq!(answer(&handed), answer(&expected), "{call}");
        let read = answer(&handed).1;
        (handed, read, logs)
    };
    let store_of = |held: bool, tells: bool| Toy {
        tells,
        ..store(held)
    };

    // One that rests on it, two steps away: its own assumption, the two rules, what is
    // seen, and that it does not go with the base. Four nodes are read, and the edges of
    // three: none that reach the base, but the one that excludes it, which the store tells
    // apart from the others.
    let top = json!({"why": ["!top3"]});
    let (mid3, top3) = (on_base(3), on_base(3) + 1);
    let (answer, read, (claimed, edges)) = run(&store_of(false, true), &top);
    assert_eq!(read, json!(5), "{}", answer.text);
    assert_eq!(claimed, [SEEN, BASE, mid3, top3]);
    // Those that reach the last only: what rests on the two others is of no matter.
    assert_eq!(edges, [BASE, mid3, top3, top3]);
    // Nothing else could give that the base does not hold: what is seen is needed.
    let needed = "known \"seen\" [host] — needed: without it, this no longer holds";
    assert!(answer.text.contains(needed), "{}", answer.text);
    // A store that does not tell them apart reads the edges that reach the base, and still
    // none of the claims they come from.
    let (again, _, (claimed, edges)) = run(&store_of(false, false), &top);
    assert_eq!(again.text, answer.text);
    assert_eq!(claimed, [SEEN, BASE, mid3, top3]);
    assert_eq!(edges, [BASE, BASE, mid3, mid3, top3, top3]);

    // Why the base is ruled out: its own assumption, what is seen, and the edge between
    // them. What each claim that rests on it stands for is read, and none of its edges.
    let base = json!({"why": ["!base"]});
    let (answer, read, (claimed, edges)) = run(&store_of(false, true), &base);
    assert_eq!(read, json!(3), "{}", answer.text);
    assert!(
        answer.text.contains("WHY !base: FOLLOWS, certain"),
        "{}",
        answer.text
    );
    assert_eq!(claimed.len(), 42);
    assert_eq!(edges, [BASE, BASE]);

    // Were one of them held as known, what is certain would contradict itself. A call
    // about the base says so; one about another claim that rests on it does not read it.
    let (answer, read, _) = run(&store_of(true, true), &base);
    assert!(answer.text.starts_with("CONTRADICTION"), "{}", answer.text);
    assert_eq!(read, json!(5), "{}", answer.text);
    let (answer, read, _) = run(&store_of(true, true), &top);
    assert!(answer.text.starts_with("CONFLICT"), "{}", answer.text);
    assert_eq!(read, json!(5), "{}", answer.text);

    // Named in a rule of the call and not asked about, the base comes as certain, with what
    // rules it out and nothing else.
    let call = json!({"rules": [{"if": ["!base"], "then": ["elsewhere"]}], "why": ["elsewhere"]});
    let (answer, read, (claimed, _)) = run(&store_of(false, true), &call);
    assert_eq!(read, json!(2), "{}", answer.text);
    assert_eq!(claimed, [SEEN, BASE]);
}

/// What makes a claim fall is found as the whole graph finds it, the first edge in its order
/// among the nearest: here two that are as near, the first of them through a claim that the
/// walk for another claim of the same call stopped short of. What a call reads with the
/// claim is then what the whole graph's theory, cut by the tool, reads.
#[cfg(feature = "harness")]
#[test]
fn what_makes_a_claim_fall_is_the_first_of_the_nearest() {
    use graph::{Link, Standing};
    let names = ["a", "b", "u", "w", "z", "b2", "x", "c2", "k1", "k2", "k3"];
    let toy = Toy {
        nodes: names
            .map(|name| {
                let standing = match name.starts_with('k') {
                    true => Standing::Known,
                    false => Standing::Assumed(1),
                };
                Some((name.to_string(), standing))
            })
            .to_vec(),
        names: names.map(String::from).to_vec(),
        // a needs b, u and w; b needs c2, u needs b2, w needs x; x needs z and b2. k1, k2
        // and k3 rule b2, z and c2 out. The walk for a stops at what is two steps from a;
        // x falls two steps from what is known either way, and its edge to z comes first.
        edges: vec![
            (0, 1, Link::Requires),
            (0, 2, Link::Requires),
            (0, 3, Link::Requires),
            (1, 7, Link::Requires),
            (2, 5, Link::Requires),
            (3, 6, Link::Requires),
            (6, 4, Link::Requires),
            (6, 5, Link::Requires),
            (8, 5, Link::Excludes),
            (9, 4, Link::Excludes),
            (10, 7, Link::Excludes),
        ],
        counts: true,
        tells: true,
        read: Default::default(),
        claimed: Default::default(),
        reaching: Default::default(),
    };
    let whole = graph::theory_of(&toy, 0..toy.nodes.len()).expect("the store reads");
    let cut = ResolveTool::over(whole).cut_as_read_by_edges();
    let handing = ResolveTool::over_graph(toy);
    let lines = |text: &str| -> Value {
        let kept = text
            .lines()
            .filter(|l| !l.starts_with("SCOPE") && !l.starts_with("REPAIR ORDER"));
        kept.collect::<Vec<_>>().into()
    };
    // a is asked about first; x is only cited, by a rule of the call.
    let call = json!({"rules": [{"if": ["!x"], "then": ["y"]}], "why": ["!a", "y"]});
    let (expected, handed) = (cut.run(&call), handing.run(&call));
    assert_eq!(alike(&lines(&handed.text)), alike(&lines(&expected.text)));
    let read = |outcome: &this_harness::Outcome| scope_of(outcome).map(|s| s["read"].clone());
    assert_eq!(read(&handed), read(&expected), "{}", handed.text);
    // x through z, which k2 rules out; b2 is read as well, being what gives u.
    assert!(handed.text.contains("never k2, z"), "{}", handed.text);
}

/// A part read from a graph and handed to another tool still says what it does not hold:
/// that something it left out may give a fact it was cut at. Bound to that tool and read on
/// its own parts, an answer does not call the fact needed, though nothing in the part would
/// give it.
#[cfg(feature = "harness")]
#[test]
fn a_part_handed_on_says_what_it_does_not_hold() {
    use graph::{Link, Standing};
    // The rain is a reason for the grass; the moss rests on the rain, and would give it.
    let names = ["rain", "grass", "moss"];
    let toy = Toy {
        nodes: names
            .map(|name| {
                let standing = match name {
                    "rain" => Standing::Known,
                    _ => Standing::Assumed(1),
                };
                Some((name.to_string(), standing))
            })
            .to_vec(),
        names: names.map(String::from).to_vec(),
        edges: vec![(0, 1, Link::Supports(1)), (2, 0, Link::Requires)],
        // The edges that reach the rain are not counted: they are not read either.
        counts: false,
        tells: false,
        read: Default::default(),
        claimed: Default::default(),
        reaching: Default::default(),
    };
    let about_grass = BTreeSet::from(["grass".to_string()]);
    let (mut part, _) = graph::theory_around(&toy, &about_grass).expect("the store reads");
    assert_eq!(part.size(), 3);
    let call = json!({"rules": [{"if": ["rain", "grass"], "then": ["wet"]}], "why": ["wet"]});
    let said = |answer: &this_harness::Outcome| {
        let from = answer.structured.as_ref().expect("an answer")["why"][0]["from"].clone();
        let grounds = from.as_array().expect("grounds");
        let rain = grounds.iter().find(|g| g["literal"] == "rain");
        rain.unwrap_or_else(|| panic!("{}", answer.text))["needed"].clone()
    };
    assert_eq!(
        said(&ResolveTool::over(part.clone()).run(&call)),
        Value::Null
    );
    // The host adds a corner of its own: the theory is then read on the parts it names.
    let lamp = part.claim("lamp").expect("room for it");
    part.assume(lamp, 1).expect("room for it");
    let answer = ResolveTool::over(part).run(&call);
    let scope = scope_of(&answer).expect("a scope");
    assert_eq!(scope["known_named_elsewhere"], json!(1), "{}", answer.text);
    assert_eq!(said(&answer), Value::Null, "{}", answer.text);
}

/// A store whose index of names is behind its nodes: a node bears the name of a claim and
/// the index does not give it. Met by an edge, it is still a node of that claim, as it is
/// when the whole store is read: what it holds as known is read with what cites it, whether
/// the name was met first by that edge or given by the call.
#[cfg(feature = "harness")]
#[test]
fn a_node_its_name_does_not_find_is_still_of_its_claim() {
    use graph::{Link, Standing};
    /// Gives the first node of a name only.
    struct Behind(Toy);
    impl graph::Graph for Behind {
        type Node = usize;
        fn named(&self, name: &str) -> Vec<usize> {
            self.0.named(name).into_iter().take(1).collect()
        }
        fn claim(&self, node: usize) -> Option<(String, Standing)> {
            self.0.claim(node)
        }
        fn links_from(&self, node: usize) -> Vec<(usize, Link)> {
            self.0.links_from(node)
        }
        fn links_to(&self, node: usize) -> Vec<(usize, Link)> {
            self.0.links_to(node)
        }
    }
    // The gate is assumed open; a first node only assumes the bridge is down, a second,
    // which the index does not give, has seen it down; an open gate and a bridge down do
    // not go together.
    let toy = Toy {
        nodes: vec![
            Some(("gate_open".into(), Standing::Assumed(2))),
            Some(("bridge_down".into(), Standing::Assumed(1))),
            Some(("bridge_down".into(), Standing::Known)),
        ],
        names: vec![
            "gate_open".into(),
            "bridge_down".into(),
            "bridge_down".into(),
        ],
        edges: vec![(0, 2, Link::Excludes)],
        counts: true,
        tells: false,
        read: Default::default(),
        claimed: Default::default(),
        reaching: Default::default(),
    };
    let whole = graph::theory_of(&toy, 0..3).expect("the store reads");
    let cut = ResolveTool::over(whole).cut_as_read_by_edges();
    let handing = ResolveTool::over_graph(Behind(toy.clone()));
    let lines = |text: &str| -> Value {
        let kept = text
            .lines()
            .filter(|l| !l.starts_with("SCOPE") && !l.starts_with("REPAIR ORDER"));
        kept.collect::<Vec<_>>().into()
    };
    let certain = |outcome: &this_harness::Outcome| {
        assert!(
            outcome.text.contains("WHY !gate_open: FOLLOWS, certain ("),
            "{}",
            outcome.text
        );
        // What the second node holds as known is among the grounds.
        let from = outcome.structured.as_ref().expect("an answer")["why"][0]["from"].clone();
        let grounds = from.as_array().expect("grounds");
        let known = |g: &Value| g["literal"] == "bridge_down" && g["kind"] == "known";
        assert!(grounds.iter().any(known), "{grounds:?}");
    };
    // The name is met by the edge: the answer is that of the whole store, cut by the tool.
    let call = json!({"why": ["!gate_open"]});
    let (expected, handed) = (cut.run(&call), handing.run(&call));
    certain(&expected);
    certain(&handed);
    assert_eq!(alike(&lines(&handed.text)), alike(&lines(&expected.text)));
    // The name is given by the call, and the second node met by the edge after: what was
    // found with the first alone is gone through again, and the answer is the same as well.
    let call = json!({"why": ["!gate_open"], "assumed": [{"claim": "bridge_down", "trust": 1}]});
    let (expected, handed) = (cut.run(&call), handing.run(&call));
    certain(&expected);
    certain(&handed);
    assert_eq!(alike(&lines(&handed.text)), alike(&lines(&expected.text)));
    let repair = &handed.structured.as_ref().expect("an answer")["repairs"][0];
    assert_eq!(
        repair["give_up"][0]["literal"],
        json!("gate_open"),
        "{}",
        handed.text
    );
    // What the call reaches: the gate, and the node that holds the bridge as known. The
    // node that only assumes it is of the bridge's own part, and is not read for the gate.
    let gate = BTreeSet::from(["gate_open".to_string()]);
    let reached = graph::reached(&Behind(toy.clone()), &gate);
    assert_eq!(reached, BTreeSet::from([0, 2]));
    // Two nodes say something of it: that the gate is assumed open, that the bridge is
    // known to be down. With the edge between them, three statements.
    let (theory, nodes) = graph::theory_around(&Behind(toy), &gate).expect("the store reads");
    assert_eq!((theory.size(), nodes), (3, 2));

    // What was found of a claim before the late node came is found again: the fence does
    // not go with the bridge down, which only the late node holds as known, and the fence
    // is met before it is. The hut, which needs the fence, falls with it, and is not read.
    let late = Toy {
        nodes: vec![
            Some(("fence".into(), Standing::Assumed(2))),
            Some(("bridge_down".into(), Standing::Assumed(1))),
            Some(("bridge_down".into(), Standing::Known)),
            Some(("gate_open".into(), Standing::Assumed(2))),
            Some(("hut".into(), Standing::Assumed(3))),
        ],
        names: ["fence", "bridge_down", "bridge_down", "gate_open", "hut"]
            .map(String::from)
            .to_vec(),
        edges: vec![
            (0, 1, Link::Excludes),
            (3, 2, Link::Requires),
            (4, 0, Link::Requires),
        ],
        counts: true,
        tells: false,
        read: Default::default(),
        claimed: Default::default(),
        reaching: Default::default(),
    };
    let whole = graph::theory_of(&late, 0..5).expect("the store reads");
    let cut = ResolveTool::over(whole).cut_as_read_by_edges();
    let handing = ResolveTool::over_graph(Behind(late));
    let call = json!({"why": ["!fence", "gate_open"]});
    let (expected, handed) = (cut.run(&call), handing.run(&call));
    assert_eq!(alike(&lines(&handed.text)), alike(&lines(&expected.text)));
    let read = |outcome: &this_harness::Outcome| scope_of(outcome).map(|s| s["read"].clone());
    assert_eq!(read(&handed), read(&expected), "{}", handed.text);
    assert!(
        handed.text.contains("WHY !fence: FOLLOWS, certain"),
        "{}",
        handed.text
    );
    assert!(!handed.text.contains("hut"), "{}", handed.text);
}

/// A node that stands for no claim may bear the name of one. Met by an edge and read as
/// standing for nothing, it is not read again when that name is met: each node once.
#[cfg(feature = "harness")]
#[test]
fn a_node_that_stands_for_nothing_is_read_once_though_it_bears_a_name() {
    use graph::{Link, Standing};
    let toy = Toy {
        nodes: vec![
            Some(("plan".into(), Standing::Assumed(2))),
            None,
            Some(("budget".into(), Standing::Assumed(1))),
        ],
        // A note about the budget, and the budget itself, under one name.
        names: vec!["plan".into(), "budget".into(), "budget".into()],
        edges: vec![(0, 1, Link::Requires), (0, 2, Link::Requires)],
        counts: true,
        tells: false,
        read: Default::default(),
        claimed: Default::default(),
        reaching: Default::default(),
    };
    let reached = graph::reached(&toy, &BTreeSet::from(["plan".to_string()]));
    assert_eq!(reached, BTreeSet::from([0, 2]));
    let mut claimed = toy.claimed.borrow().clone();
    claimed.sort_unstable();
    assert_eq!(claimed, [0, 1, 2]);
    // And the edge to it carries no rule: the plan needs the budget, nothing else.
    let (theory, read) =
        graph::theory_around(&toy, &BTreeSet::from(["plan".to_string()])).expect("it reads");
    assert_eq!((theory.size(), read), (3, 2));
}

/// Asked why of a fact, a call reads all that names it, and with it the facts tied to it by
/// what names nothing else. Of those, the rest of the host may say more: here the plans that
/// rest on the second fact, which the call does not read, however many they are. The answer
/// says so, read from the theory or from the graph.
#[cfg(feature = "harness")]
#[test]
fn a_fact_tied_to_the_one_asked_about_may_be_named_elsewhere() {
    use graph::{Link, Standing};
    let mut toy = Toy {
        nodes: vec![
            Some(("launch".into(), Standing::Known)),
            Some(("signed".into(), Standing::Known)),
            Some(("party".into(), Standing::Assumed(1))),
        ],
        names: ["launch", "signed", "party"].map(String::from).to_vec(),
        // The launch is a reason for the signature; the party rests on the launch.
        edges: vec![(0, 1, Link::Supports(2)), (2, 0, Link::Requires)],
        counts: true,
        tells: false,
        read: Default::default(),
        claimed: Default::default(),
        reaching: Default::default(),
    };
    for plan in 0..30 {
        let name = format!("plan{plan}");
        toy.nodes.push(Some((name.clone(), Standing::Assumed(2))));
        toy.names.push(name);
        toy.edges.push((3 + plan, 1, Link::Requires));
    }
    // And the signature rules a forgery out: of no matter to why the launch is so.
    toy.nodes
        .push(Some(("forged".into(), Standing::Assumed(1))));
    toy.names.push("forged".into());
    toy.edges.push((1, 33, Link::Excludes));
    let nodes = 0..toy.nodes.len();
    let whole = graph::theory_of(&toy, nodes.clone()).expect("the store reads");
    let call = json!({"why": ["launch"]});
    // Both facts, the reason one is for the other, the party and its rule, not the plan.
    // The signature is read as known, and the plan would give it too. Of the launch, all
    // that names it is read, and what holds it is said needed. Read from the graph or from
    // the theory, the same.
    let cut = ResolveTool::over(whole).cut_as_read_by_edges();
    for tool in [ResolveTool::over_graph(toy.clone()), cut] {
        let answer = tool.run(&call);
        let scope = scope_of(&answer).expect("a scope");
        assert_eq!(scope["read"], json!(5), "{}", answer.text);
        assert_eq!(scope["known_named_elsewhere"], json!(1), "{}", answer.text);
        assert!(!answer.text.contains("plan"), "{}", answer.text);
        let needed = "known \"launch\" [host] — needed: without it, this no longer holds";
        assert!(answer.text.contains(needed), "{}", answer.text);
    }
    // Of the plans, the graph read one: enough to say that something could give the
    // signature, and that it was not looked into. Of the forgery, only that it is not
    // known, which would tie it to the signature: none of its edges.
    toy.claimed.borrow_mut().clear();
    toy.read.borrow_mut().clear();
    ResolveTool::over_graph(toy.clone()).run(&call);
    let mut claimed = toy.claimed.borrow().clone();
    claimed.sort_unstable();
    assert_eq!(claimed, [0, 1, 2, 3, 33]);
    assert!(!toy.read.borrow().contains(&33));
    // Were the signature what the launch needs, the rule between the two facts would say
    // nothing that is not certain: neither it nor the signature is read.
    toy.edges[0].2 = Link::Requires;
    let whole = graph::theory_of(&toy, nodes).expect("the store reads");
    let cut = ResolveTool::over(whole).cut_as_read_by_edges();
    for tool in [ResolveTool::over_graph(toy), cut] {
        let answer = tool.run(&call);
        let scope = scope_of(&answer).expect("a scope");
        assert_eq!(scope["read"], json!(3), "{}", answer.text);
        assert!(scope["known_named_elsewhere"].is_null(), "{}", answer.text);
        assert!(!answer.text.contains("signed"), "{}", answer.text);
    }
}

/// A host in groups of claims, with claims of no group that any group may cite, held as
/// known, held both ways, assumed or left alone. Some groups have a choice of their own,
/// and some hosts a choice that no claim is tied to.
fn audited_host(rng: &mut Rng) -> Value {
    let groups = 2 + rng.below(5) as usize;
    let size = 2 + rng.below(3);
    // One host in three says nothing false of anything: most of those hold together.
    let calm = rng.below(3) == 0;
    let chooses: Vec<bool> = (0..groups).map(|_| rng.below(3) == 0).collect();
    let mut choices = serde_json::Map::new();
    for g in (0..groups).filter(|&g| chooses[g]) {
        choices.insert(format!("g{g}k"), json!(["a", "b", "c"]));
    }
    let lit = |rng: &mut Rng, g: usize| -> String {
        let sign = if calm || rng.flip() { "" } else { "!" };
        match rng.below(8) {
            0 => format!("{sign}h{}", rng.below(3)),
            1 if chooses[g] => format!("{sign}g{g}k={}", ["a", "b", "c"][rng.below(3) as usize]),
            _ => format!("{sign}g{g}c{}", rng.below(size)),
        }
    };
    let mut known = vec![];
    for hub in ["h0", "h1", "h2"] {
        match rng.below(6) {
            0 | 1 => known.push(hub.to_string()),
            2 if !calm => known.push(format!("!{hub}")),
            3 if !calm => known.extend([hub.to_string(), format!("!{hub}")]),
            _ => {}
        }
    }
    let (mut assumed, mut rules) = (vec![], vec![]);
    for g in 0..groups {
        for _ in 0..rng.below(2) {
            known.push(lit(rng, g));
        }
        for _ in 0..1 + rng.below(3) {
            assumed.push(json!({"claim": lit(rng, g), "trust": 1 + rng.below(4)}));
        }
        for _ in 0..1 + rng.below(4) {
            let (a, b, c) = (lit(rng, g), lit(rng, g), lit(rng, g));
            rules.push(match rng.below(5) {
                0 => json!({"if": [a], "then": [b]}),
                4 => json!({"if": [a], "then": [b, c]}),
                1 if !calm => json!({"never": [a, b]}),
                2 => json!({"any": [a, b, c]}),
                _ => json!({"if": [a, b], "then": [c], "trust": 1 + rng.below(3)}),
            });
        }
    }
    if rng.below(12) == 0 {
        // A rule that names nothing: the host is then one part.
        rules.push(json!({"at_least": 0, "of": []}));
    }
    match rng.below(8) {
        // A choice no claim is tied to: a part with no claim to call it by.
        0 if !calm => {
            choices.insert("solo".into(), json!(["x", "y"]));
            known.extend(["solo=x".to_string(), "solo=y".to_string()]);
        }
        1 => {
            choices.insert("solo".into(), json!(["x", "y"]));
            known.push("solo=y".into());
        }
        _ => {}
    }
    json!({"known": known, "assumed": assumed, "rules": rules, "choices": choices})
}

/// The literal an audit gives to ask about a part: its first claim, or a value of its
/// first choice, as the host's request wrote it.
fn asked_of(request: &Value, name: &str) -> String {
    match request["choices"][name].as_array() {
        Some(values) => format!("{name}={}", values[0].as_str().expect("a value")),
        None => name.to_string(),
    }
}

/// An audit says of a theory what reading it whole says, and of each part what reading
/// that part alone says. On 3 000 hosts: it holds exactly when the whole theory holds
/// together; the parts it finds not to hold are the ones that, read alone, do not; each
/// part it shows carries the answer of that part read alone, its statements called by
/// their place in the host, and that conflict is one of the host, checked with the solver
/// alone; what it does not show, it counts and names.
#[test]
fn an_audit_says_what_each_part_read_alone_says() {
    audits_say_what_each_part_read_alone_says(false);
}

/// A chain that an observation refutes, each of its claims assumed: each assumption is a
/// part of its own that what is certain rules out, and is given up on its own, in memory
/// and as a store read by its edges is cut. What a fact needs is certain as well: in
/// memory, it links nothing; read by edges, where finding it would mean reading all that
/// rests on it, it links like any other claim. Each audit names what the call that goes
/// with it reads.
#[cfg(feature = "harness")]
#[test]
fn a_refuted_chain_is_one_part_for_each_assumption() {
    let host = |request: Value| Theory::parse(&request).expect("the host reads").0;
    let cost = |answer: &Value| answer["repairs"][0]["cost"].clone();
    // Of an audit: how many parts are torn, of how many, and what mending each shown costs.
    let audited = |audit: &Audit| {
        let shown = audit.json()["shown"].as_array().expect("parts").clone();
        let costs: Vec<Value> = shown.iter().map(|part| cost(&part["answer"])).collect();
        (audit.torn(), audit.parts(), costs)
    };
    // Of a call: what mending costs, what it read, and how many parts are torn elsewhere.
    let asked = |tool: ResolveTool, call: &Value| {
        let answer = tool.run(call);
        let scope = scope_of(&answer).expect("a scope");
        let found = structured(&answer);
        (cost(&found), scope["read"].clone(), scope["torn"].clone())
    };
    let counted = |tool: AuditTool| structured(&tool.run(&json!({})))["torn"].clone();

    let refuted = host(json!({
        "known": ["seen"],
        "assumed": [{"claim": "c0", "trust": 5}, {"claim": "c1", "trust": 5},
                    {"claim": "c2", "trust": 5}, {"claim": "lamp", "trust": 1}],
        "rules": [{"never": ["seen", "c0"]}, {"if": ["c1"], "then": ["c0"]},
                  {"if": ["c2"], "then": ["c1"]}, {"if": ["lamp"], "then": ["light"]}],
    }));
    // The last claim: its own assumption, and what rules it out, which is what is seen and
    // three rules. The two other assumptions are parts that do not hold elsewhere.
    let call = json!({"why": ["!c2"]});
    let each = (3, 4, vec![json!(5); 3]);
    let last = (json!(5), json!(5), json!(2));
    assert_eq!(audited(&refuted.audit(Limits::DEFAULT, 5)), each);
    assert_eq!(asked(ResolveTool::over(refuted.clone()), &call), last);
    let by_edges = refuted.audit_as_read_by_edges(Limits::DEFAULT, 5);
    assert_eq!(audited(&by_edges), each);
    let tool = ResolveTool::over(refuted).cut_as_read_by_edges();
    assert_eq!(asked(tool, &call), last);

    // What is seen needs a base, with which neither of two assumptions goes.
    let needed = host(json!({
        "known": ["seen"],
        "assumed": [{"claim": "c0", "trust": 5}, {"claim": "c1", "trust": 5}],
        "rules": [{"if": ["seen"], "then": ["base"]}, {"never": ["base", "c0"]},
                  {"never": ["base", "c1"]}],
    }));
    let call = json!({"why": ["!c1"]});
    // In memory: two parts, and the call reads one, with what gives the base.
    let audit = needed.audit(Limits::DEFAULT, 5);
    assert_eq!(audited(&audit), (2, 2, vec![json!(5); 2]));
    assert_eq!(
        asked(ResolveTool::over(needed.clone()), &call),
        (json!(5), json!(4), json!(1))
    );
    // By edges: the base ties the two, both given up at once, and the call reads it all.
    let audit = needed.audit_as_read_by_edges(Limits::DEFAULT, 5);
    assert_eq!(audited(&audit), (1, 1, vec![json!(10)]));
    let tool = ResolveTool::over(needed.clone()).cut_as_read_by_edges();
    let answer = tool.run(&call);
    assert_eq!(cost(&structured(&answer)), json!(10), "{}", answer.text);
    assert!(scope_of(&answer).is_none(), "{}", answer.text);
    // The tools say the same as the audits, each of its own cut.
    assert_eq!(counted(AuditTool::over(needed.clone())), json!(2));
    let by_edges = AuditTool::over(needed).cut_as_read_by_edges();
    assert_eq!(counted(by_edges), json!(1));
}

/// The same of the audit that cuts a theory only at what it states as known, as a store
/// read by its edges is cut ([`Theory::audit_as_read_by_edges`]).
#[test]
fn an_audit_cut_as_a_graph_says_what_each_part_read_alone_says() {
    audits_say_what_each_part_read_alone_says(true);
}

fn audits_say_what_each_part_read_alone_says(by_edges: bool) {
    use super::focus::Parts;
    use crate::cdcl_open::{Budget, Options, Witness, solve};
    let ample = Budget {
        conflicts: 1_000_000,
        decisions: 50_000_000,
        propagations: 2_000_000_000,
        steps: 20_000_000_000,
    };
    let has_model =
        |vars: usize, clauses: &[Vec<i32>]| match solve(vars, clauses, ample, Options::default())
            .expect("it loads")
            .witness
        {
            Witness::Model(_) => true,
            Witness::Refuted { .. } => false,
            Witness::Unknown => panic!("a handful of statements, undecided"),
        };
    let alone = Query {
        why: vec![],
        repairs: 1,
        consequences: false,
    };
    let mut rng = Rng(0x00a0_d175_0f5e_ed01);
    let (mut held, mut torn_hosts, mut shown_parts, mut hidden, mut whole_hosts) = (0, 0, 0, 0, 0);
    let mut chosen = 0;
    for case in 0..3_000 {
        let request = audited_host(&mut rng);
        let Ok((host, _)) = Theory::parse(&request) else {
            continue;
        };
        let show = rng.below(4) as usize;
        let audit = match by_edges {
            true => host.audit_as_read_by_edges(Limits::DEFAULT, show),
            false => host.audit(Limits::DEFAULT, show),
        };
        let shown = || format!("case {case}\n{request}\n{}", audit.text());
        // Read whole, by the engine that knows nothing of parts.
        let whole = host.resolve(&alone, Limits::DEFAULT).status();
        assert_eq!(audit.holds(), whole == Status::Consistent, "{}", shown());
        assert_eq!(audit.unsettled(), 0, "{}", shown());
        let certainty = match by_edges {
            true => Certainty::Falls,
            false => Certainty::Given,
        };
        let parts = Parts::cut(&host, certainty);
        let json = audit.json();
        let listed = |key: &str| -> Vec<String> {
            let names = json[key].as_array().expect("names").iter();
            names
                .map(|n| n.as_str().expect("a name").to_string())
                .collect()
        };
        if parts.loose() {
            // One part: the host itself.
            whole_hosts += 1;
            assert_eq!(audit.parts(), 1, "{}", shown());
            assert_eq!(
                audit.torn(),
                usize::from(whole != Status::Consistent),
                "{}",
                shown()
            );
            continue;
        }
        // Each part read alone.
        let mut expected = vec![];
        for part in parts.stated() {
            let reach = parts.take(&host, &BTreeSet::from([part])).expect("a part");
            let answer = reach.theory.resolve(&alone, Limits::DEFAULT);
            if answer.status() != Status::Consistent {
                expected.push((part, reach, answer));
            }
        }
        assert_eq!(audit.parts(), parts.stated().count(), "{}", shown());
        assert_eq!(audit.torn(), expected.len(), "{}", shown());
        assert_eq!(json["torn"], json!(expected.len()), "{}", shown());
        let status = match expected.len() {
            0 => "holds",
            _ => "torn",
        };
        assert_eq!(json["status"], status, "{}", shown());
        assert_eq!(json["statements"], json!(host.size()), "{}", shown());
        match expected.is_empty() {
            true => held += 1,
            false => torn_hosts += 1,
        }
        // The first of them are shown, each as it reads alone.
        let parts_shown = json["shown"].as_array().expect("parts shown");
        assert_eq!(parts_shown.len(), show.min(expected.len()), "{}", shown());
        let written = engine::Engine::new(&host, Limits::DEFAULT);
        for (part, (id, reach, answer)) in parts_shown.iter().zip(&expected) {
            shown_parts += 1;
            let names: Vec<&str> = parts.names(&host, *id).collect();
            assert_eq!(part["named"], json!(names.len()), "{}", shown());
            assert_eq!(
                part["names"],
                json!(names[..names.len().min(8)]),
                "{}",
                shown()
            );
            assert_eq!(part["statements"], json!(reach.items.len()), "{}", shown());
            let theirs = &part["answer"];
            let mine = answer.json(&reach.theory);
            for key in ["status", "repairs", "cheapest_proved"] {
                // Places differ, the rest is the part's answer.
                if key != "repairs" {
                    assert_eq!(theirs[key], mine[key], "{key}\n{}", shown());
                }
            }
            // Its conflict, at the host's places: statements of the host that cannot hold
            // together, none of which can be dropped.
            let at_host: Vec<usize> = theirs["conflict"]["items"]
                .as_array()
                .expect("a conflict")
                .iter()
                .map(|item| item["id"].as_u64().expect("a place") as usize)
                .collect();
            let local: Vec<usize> = mine["conflict"]["items"]
                .as_array()
                .expect("a conflict")
                .iter()
                .map(|item| reach.items[item["id"].as_u64().expect("a place") as usize] as usize)
                .collect();
            assert_eq!(at_host, local, "{}", shown());
            for (item, place) in theirs["conflict"]["items"]
                .as_array()
                .unwrap()
                .iter()
                .zip(&at_host)
            {
                let said = host.describe(ItemId(*place));
                assert!(
                    item["text"]
                        .as_str()
                        .is_some_and(|text| text.starts_with(&said)),
                    "{said} at {place}\n{}",
                    shown()
                );
            }
            let (vars, clauses) = written.clauses_of(&at_host, None);
            assert!(!has_model(vars, &clauses), "{at_host:?} hold\n{}", shown());
            if theirs["conflict"]["smallest"] == json!(true) {
                for dropped in &at_host {
                    let rest: Vec<usize> =
                        at_host.iter().copied().filter(|g| g != dropped).collect();
                    let (vars, clauses) = written.clauses_of(&rest, None);
                    assert!(has_model(vars, &clauses), "without {dropped}\n{}", shown());
                }
            }
            assert!(
                audit.text().contains(&answer.text(&reach.theory)),
                "{}",
                shown()
            );
        }
        // The others are counted, and a literal of each is given to ask about.
        let others = listed("not_shown");
        let expected_names: Vec<String> = expected[parts_shown.len()..]
            .iter()
            .map(|(id, _, _)| asked_of(&request, parts.names(&host, *id).next().expect("a name")))
            .collect();
        assert_eq!(others, expected_names, "{}", shown());
        hidden += others.len();
        chosen += others.iter().filter(|name| name.contains('=')).count();
        assert_eq!(
            audit.text().contains("NOT SHOWN"),
            !others.is_empty(),
            "{}",
            shown()
        );
        assert!(listed("not_settled").is_empty(), "{}", shown());
    }
    println!(
        "{held} hosts that hold, {torn_hosts} that do not, {shown_parts} parts shown and \
         {hidden} named without being shown ({chosen} by a choice), {whole_hosts} hosts read \
         as one part"
    );
    assert!(
        held > 300
            && torn_hosts > 1_000
            && shown_parts > 1_000
            && hidden > 500
            && chosen > 20
            && whole_hosts > 100,
        "{held} {torn_hosts} {shown_parts} {hidden} {chosen} {whole_hosts}"
    );
}

/// The answer of a tool call, as a program reads it.
#[cfg(feature = "harness")]
fn structured(outcome: &this_harness::Outcome) -> Value {
    outcome.structured.clone().expect("a structured answer")
}

/// An answer without the mark a bound call puts on what its host said.
#[cfg(feature = "harness")]
fn unmarked(value: &Value) -> Value {
    match value {
        Value::String(text) => Value::String(text.replace(" [host]", "")),
        Value::Array(values) => values.iter().map(unmarked).collect(),
        Value::Object(fields) => Value::Object(
            fields
                .iter()
                .map(|(key, value)| (key.clone(), unmarked(value)))
                .collect(),
        ),
        other => other.clone(),
    }
}

/// What an audit names is where a call finds it: asking `resolve_claims`, bound to the
/// same host, why of the literal an audit gives for a part reads that part, and finds
/// what the audit found — the same conflict and the same way out when the audit showed
/// the part, a conflict when it only named it. A part made of claims held as known is
/// the one case where the call reads more than the part: all that names the claim.
#[test]
#[cfg(feature = "harness")]
fn what_an_audit_names_is_where_a_call_finds_it() {
    audits_name_what_calls_find(false);
}

/// The same when the audit and the calls cut the host only at what it states as known
/// ([`AuditTool::cut_at_what_is_stated`], [`ResolveTool::cut_at_what_is_stated`]): what
/// the one names is where the other finds it, as on a store read by its edges.
#[cfg(feature = "harness")]
#[test]
fn what_an_audit_cut_as_a_graph_names_is_where_a_call_finds_it() {
    audits_name_what_calls_find(true);
}

#[cfg(feature = "harness")]
fn audits_name_what_calls_find(by_edges: bool) {
    let cut = |tool: ResolveTool| match by_edges {
        true => tool.cut_as_read_by_edges(),
        false => tool,
    };
    let audited = |tool: AuditTool| match by_edges {
        true => tool.cut_as_read_by_edges(),
        false => tool,
    };
    let mut rng = Rng(0x00a0_d175_0f5e_ed02);
    let (mut shown_parts, mut named_parts, mut by_choice, mut sound) = (0, 0, 0, 0);
    let mut wider = 0;
    for case in 0..1_500 {
        let request = audited_host(&mut rng);
        let Ok((host, _)) = Theory::parse(&request) else {
            continue;
        };
        if super::focus::Parts::of(&host).loose() {
            continue;
        }
        let sure = Sure::of(
            &request,
            match by_edges {
                true => Certainty::Falls,
                false => Certainty::Given,
            },
        );
        let show = rng.below(3) as usize;
        let audit = audited(AuditTool::over(host.clone())).run(&json!({"show": show}));
        assert!(
            audit.failed.is_none() && audit.refused.is_none(),
            "case {case}"
        );
        let found = structured(&audit);
        let bound = cut(ResolveTool::over(host.clone()));
        let ask = |literal: &Value| {
            let literal = literal.as_str().expect("a literal");
            let answer = bound.run(&json!({"why": [literal]}));
            assert!(
                answer.failed.is_none() && answer.refused.is_none(),
                "case {case}: why {literal}\n{request}\n{}",
                answer.text
            );
            structured(&answer)
        };
        for part in found["shown"].as_array().expect("parts shown") {
            let theirs = ask(&part["ask"]);
            shown_parts += 1;
            // A bound call marks what the host said, since the call may say more, and
            // counts what a way out costs the host apart from what it costs the call.
            let mut theirs = unmarked(&theirs);
            for repair in theirs["repairs"].as_array_mut().into_iter().flatten() {
                let fields = repair.as_object_mut().expect("a way out");
                assert_eq!(fields.remove("call_cost"), Some(json!(0)), "case {case}");
                assert_eq!(fields.remove("host_cost"), Some(fields["cost"].clone()));
            }
            let asked = part["ask"].as_str().expect("a literal");
            if sure.is.contains_key(asked) {
                // A part of claims held for certain: asked why of one, a call reads all
                // that names it, this part among the rest.
                wider += 1;
                assert_ne!(theirs["status"], "consistent", "case {case}: {asked}");
                continue;
            }
            for key in ["status", "conflict", "repairs", "cheapest_proved"] {
                assert_eq!(
                    theirs[key], part["answer"][key],
                    "case {case}: {key} of {asked}\n{request}\n{}",
                    audit.text
                );
            }
        }
        for literal in found["not_shown"].as_array().expect("parts named") {
            let theirs = ask(literal);
            named_parts += 1;
            by_choice += usize::from(literal.as_str().is_some_and(|l| l.contains('=')));
            assert!(
                theirs["status"] == "conflict" || theirs["status"] == "contradiction",
                "case {case}: {literal} is {}\n{request}\n{}",
                theirs["status"],
                audit.text
            );
        }
        if found["status"] == "holds" {
            // Nothing a call names is then in conflict.
            sound += 1;
            if let Some(name) = host.claims.first() {
                assert_eq!(ask(&json!(name))["status"], "consistent", "case {case}");
            }
        }
    }
    println!(
        "{shown_parts} parts shown and asked again ({wider} through a claim held as known), \
         {named_parts} only named ({by_choice} by a choice), {sound} hosts that hold"
    );
    assert!(
        shown_parts > 500 && wider > 20 && named_parts > 500 && by_choice > 10 && sound > 200,
        "{shown_parts} {wider} {named_parts} {by_choice} {sound}"
    );
}

/// The audit as a tool: what it says of a host with three parts, two of which do not
/// hold, and what a call may ask of it.
#[test]
#[cfg(feature = "harness")]
fn the_audit_tool_shows_where_a_host_does_not_hold() {
    let (host, _) = Theory::parse(&json!({
        "known": ["paid", "!shipped", "door_locked", "!has_key", "sunny"],
        "assumed": [{"claim": "can_enter", "trust": 2}, {"claim": "picnic", "trust": 1}],
        "rules": [
            {"name": "paid orders ship", "if": ["paid"], "then": ["shipped"]},
            {"name": "needs key", "if": ["door_locked", "can_enter"], "then": ["has_key"]},
            {"name": "fair weather", "if": ["sunny"], "then": ["picnic"]}
        ]
    }))
    .expect("a host");
    let tool = AuditTool::over(host.clone());
    // No argument: the first parts that do not hold, in full.
    let all = tool.run(&Value::Null);
    assert!(
        all.failed.is_none() && all.refused.is_none(),
        "{}",
        all.text
    );
    let found = structured(&all);
    assert_eq!(found["status"], "torn", "{}", all.text);
    assert_eq!(found["torn"], 2, "{}", all.text);
    assert_eq!(found["unsettled"], 0, "{}", all.text);
    assert_eq!(found["statements"], json!(host.size()), "{}", all.text);
    assert!(
        all.text.starts_with(
            "TORN: 2 of the 3 parts do not hold together on their own (10 statements and rules \
             read). Nothing in one part bears on another: each is mended on its own, and \
             asking why of one of its claims says more of it.\n\nPART 1 of 2, 3 statements \
             and rules about \"paid\", \"shipped\":\nCONTRADICTION, proved ("
        ),
        "{}",
        all.text
    );
    assert!(all.text.contains("PART 1 of 2"), "{}", all.text);
    assert!(all.text.contains("PART 2 of 2"), "{}", all.text);
    assert!(!all.text.contains("NOT SHOWN"), "{}", all.text);
    let shown = found["shown"].as_array().expect("parts shown");
    assert_eq!(shown.len(), 2, "{}", all.text);
    // What is known and cannot hold is a contradiction; what an assumption breaks is a
    // conflict, with what to give up.
    let by_status = |status: &str| {
        shown
            .iter()
            .find(|part| part["answer"]["status"] == status)
            .unwrap_or_else(|| panic!("no part in {status}\n{}", all.text))
    };
    // Two claims held as known and tied by a rule are a part of their own.
    let order = by_status("contradiction");
    assert_eq!(order["names"], json!(["paid", "shipped"]), "{}", all.text);
    assert_eq!(order["ask"], "paid", "{}", all.text);
    assert_eq!(order["statements"], 3, "{}", all.text);
    // What a part cites of what is known is read with it, and is not one of its names.
    let door = by_status("conflict");
    assert_eq!(door["names"], json!(["can_enter"]), "{}", all.text);
    assert_eq!(door["ask"], "can_enter", "{}", all.text);
    assert_eq!(door["statements"], 4, "{}", all.text);
    let given_up: Vec<&str> = door["answer"]["repairs"][0]["give_up"]
        .as_array()
        .expect("a way out")
        .iter()
        .map(|item| item["text"].as_str().expect("words"))
        .collect();
    assert_eq!(given_up.len(), 1, "{}", all.text);
    assert!(given_up[0].contains("can_enter"), "{}", all.text);
    // Each statement is called by its place in the host.
    for part in shown {
        for item in part["answer"]["conflict"]["items"]
            .as_array()
            .expect("items")
        {
            let place = item["id"].as_u64().expect("a place") as usize;
            let said = host.describe(ItemId(place));
            assert!(
                item["text"].as_str().is_some_and(|t| t.starts_with(&said)),
                "{said} at {place}\n{}",
                all.text
            );
        }
    }
    // Fewer shown: the rest is counted and named.
    let one = tool.run(&json!({"show": 1}));
    let found = structured(&one);
    assert_eq!(
        found["shown"].as_array().map(Vec::len),
        Some(1),
        "{}",
        one.text
    );
    assert_eq!(
        found["not_shown"].as_array().map(Vec::len),
        Some(1),
        "{}",
        one.text
    );
    assert!(one.text.contains("NOT SHOWN: 1 more"), "{}", one.text);
    let none = tool.run(&json!({"show": 0}));
    let found = structured(&none);
    assert_eq!(found["torn"], 2, "{}", none.text);
    assert_eq!(found["shown"], json!([]), "{}", none.text);
    assert_eq!(
        found["not_shown"].as_array().map(Vec::len),
        Some(2),
        "{}",
        none.text
    );
    assert!(!none.text.contains("PART 1"), "{}", none.text);
    // A call that does not say how many shows five; one may ask for fifty.
    let many = AuditTool::over(host_in_parts(1_000, 10, 2));
    for (arguments, shown) in [(Value::Null, 5), (json!({}), 5), (json!({"show": 50}), 50)] {
        let found = structured(&many.run(&arguments));
        assert_eq!(found["torn"], 108, "{arguments}");
        assert_eq!(
            found["shown"].as_array().map(Vec::len),
            Some(shown),
            "{arguments}"
        );
        let named = found["not_shown"].as_array().map(Vec::len);
        assert_eq!(named, Some((108 - shown).min(32)), "{arguments}");
    }
}

/// A host that holds says so, and a call the tool cannot read is refused before the host
/// is read.
#[test]
#[cfg(feature = "harness")]
fn the_audit_tool_refuses_what_it_cannot_read() {
    use std::cell::Cell;
    use std::rc::Rc;
    let (host, _) = Theory::parse(&json!({
        "known": ["a"], "assumed": ["b"], "rules": [{"if": ["a"], "then": ["b"]}]
    }))
    .expect("a host");
    let reads = Rc::new(Cell::new(0));
    let counted = reads.clone();
    let tool = AuditTool::over_live(move || {
        counted.set(counted.get() + 1);
        Ok(host.clone())
    });
    let sound = tool.run(&json!({}));
    assert!(sound.text.starts_with("HOLDS: "), "{}", sound.text);
    assert_eq!(structured(&sound)["status"], "holds");
    assert_eq!(structured(&sound)["shown"], json!([]));
    assert_eq!(reads.get(), 1);
    for (arguments, said) in [
        (json!({"show": 51}), "\"show\" is a count from 0 to 50"),
        (json!({"show": -1}), "\"show\" is a count from 0 to 50"),
        (json!({"show": 1.5}), "\"show\" is a count from 0 to 50"),
        (json!({"show": "all"}), "\"show\" is a count from 0 to 50"),
        (json!({"why": ["a"]}), "unknown field \"why\""),
        (json!(["show"]), "the arguments are an object"),
    ] {
        let refused = tool.run(&arguments);
        assert!(refused.invalid_arguments, "{arguments}");
        assert!(refused.text.contains(said), "{arguments}: {}", refused.text);
        assert!(
            refused.text.starts_with("audit_claims: "),
            "{}",
            refused.text
        );
    }
    // None of them read the host.
    assert_eq!(reads.get(), 1);
    assert_eq!(
        structured(&tool.run(&json!({"show": 50})))["status"],
        "holds"
    );
    assert_eq!(reads.get(), 2);
    // A host that cannot be read says why, and the call fails with it.
    let closed = AuditTool::over_live(|| Err("the store is closed".into())).named("check_store");
    let failed = closed.run(&Value::Null);
    assert_eq!(failed.failed.as_deref(), Some("host unreadable"));
    assert_eq!(
        failed.text,
        "check_store: the host could not be read: the store is closed"
    );
}

/// A host that cuts its own theory says where, claim by claim: only of a claim of that
/// theory. A value of a choice, or a claim of another theory, is refused and not counted.
#[test]
fn only_a_claim_of_the_theory_is_said_to_be_named_elsewhere() {
    let mut part = Theory::new();
    let sun = part.claim("sun").unwrap();
    part.known(sun).unwrap();
    part.choice("season", &["dry", "wet"]).unwrap();
    let dry = part.pick("season", "dry").unwrap();
    assert_eq!(part.known_named_elsewhere(), 0);
    assert_eq!(part.named_elsewhere(sun), Ok(()));
    assert_eq!(part.named_elsewhere(sun), Ok(()));
    assert_eq!(part.known_named_elsewhere(), 1);
    let refused = Err("not a claim of this theory".to_string());
    assert_eq!(part.named_elsewhere(dry), refused);
    let mut other = Theory::new();
    other.claim("sun").unwrap();
    let rain = other.claim("rain").unwrap();
    assert_eq!(part.named_elsewhere(rain), refused);
    assert_eq!(part.known_named_elsewhere(), 1);
}

/// A call for an audit says how many parts to show, or nothing: read the same way by the
/// harness tool and by a host that offers the audit without the harness.
#[test]
fn an_audit_is_asked_for_with_a_count_or_nothing() {
    assert_eq!(audit_shown(&Value::Null), Ok(5));
    assert_eq!(audit_shown(&json!({})), Ok(5));
    for count in [0usize, 1, 50] {
        assert_eq!(audit_shown(&json!({"show": count})), Ok(count));
    }
    for (wrong, said) in [
        (json!({"show": 51}), "\"show\" is a count from 0 to 50"),
        (json!({"show": -1}), "\"show\" is a count from 0 to 50"),
        (json!({"show": 1.5}), "\"show\" is a count from 0 to 50"),
        (json!({"show": "all"}), "\"show\" is a count from 0 to 50"),
        (json!({"show": null}), "\"show\" is a count from 0 to 50"),
        (
            json!({"show": 1, "why": ["a"]}),
            "unknown field \"why\"; the only one is \"show\"",
        ),
        (json!(["show"]), "the arguments are an object"),
        (json!(3), "the arguments are an object"),
    ] {
        assert_eq!(audit_shown(&wrong), Err(said.to_string()), "{wrong}");
    }
    let schema = audit_parameters();
    assert_eq!(schema["type"], "object");
    assert_eq!(schema["additionalProperties"], false);
    let fields = schema["properties"].as_object().expect("fields");
    assert_eq!(fields.keys().collect::<Vec<_>>(), ["show"]);
    assert_eq!(
        (&fields["show"]["minimum"], &fields["show"]["maximum"]),
        (&json!(0), &json!(50))
    );
}

/// An audit shows the parts it was asked for, names thirty-two of the others and counts the
/// rest; the same for the parts the limits leave unsettled, of which it says that it does
/// not know.
#[test]
fn an_audit_counts_what_it_neither_shows_nor_names() {
    // Chains of ten claims, every other one refuted at its end. That its last claim does
    // not hold is known, so none of the chain does, for certain: each claim assumed along
    // it is a part of its own that does not hold, mended by giving that one up. Two or
    // three a chain: 108 in fifty chains.
    let host = host_in_parts(1_000, 10, 2);
    let audit = host.audit(Limits::DEFAULT, 3);
    assert_eq!((audit.torn(), audit.unsettled()), (108, 0));
    assert!(!audit.holds());
    let (text, json) = (audit.text(), audit.json());
    let lead = format!(
        "TORN: 108 of the {} parts do not hold together on their own ({} statements and rules \
         read).",
        audit.parts(),
        host.size()
    );
    assert!(text.starts_with(&lead), "{text}");
    assert_eq!(json["shown"].as_array().map(Vec::len), Some(3));
    assert_eq!(json["not_shown"].as_array().map(Vec::len), Some(32));
    // The first chain has two: where it starts, and a claim assumed half way. Each is
    // shown with what it rests on, down to the end of the chain.
    assert!(
        text.contains("PART 1 of 108, 11 statements and rules about \"c10\":\nCONFLICT")
            && text.contains("PART 2 of 108, 7 statements and rules about \"c14\":\nCONFLICT")
            && text.contains("give up assumed \"c14\" (trust 5)"),
        "{text}"
    );
    // The fourth is the first not shown.
    assert_eq!(json["not_shown"][0], "c35");
    assert!(text.contains("PART 3 of 108, "), "{text}");
    assert!(!text.contains("PART 4 of 108"), "{text}");
    assert!(
        text.contains("NOT SHOWN: 105 more parts do not hold together. Asking why of one of")
            && text.ends_with("\"c330\", and 73 more."),
        "{text}"
    );
    // The last claim of a chain, known to be false and assumed as well, is one of them.
    assert_eq!(json["not_shown"][10], "c119");
    // One torn part, of several: said in the singular, and nothing is left unshown. The
    // first chain holds c3 as known and now c5 as known not to hold: c4 follows from the
    // one, and the rule from c4 to c5 has then no room left.
    let mut one = host_in_parts(30, 10, 0);
    let c5 = one.claim("c5").unwrap();
    one.known(!c5).unwrap();
    let audit = one.audit(Limits::DEFAULT, 5);
    let text = audit.text();
    assert_eq!((audit.parts(), audit.torn()), (5, 1), "{text}");
    assert!(
        text.starts_with("TORN: 1 of the 5 parts does not hold together on its own ("),
        "{text}"
    );
    assert!(
        text.contains("PART 1 of 1, 4 statements and rules about \"c4\", \"c5\":\nCONTRADICTION")
            && !text.contains("NOT SHOWN"),
        "{text}"
    );
    let audit = one.audit(Limits::DEFAULT, 0);
    assert!(
        audit.text().ends_with(
            "NOT SHOWN: 1 more part does not hold together. Asking why of one of these \
             reads its part: \"c4\"."
        ),
        "{}",
        audit.text()
    );

    // Thirty-four parts too hard for the limits, each a question of pigeons and holes.
    let holes: Vec<String> = (0..8).map(|h| format!("h{h}")).collect();
    let mut hard = Theory::new();
    for part in 0..34 {
        for pigeon in 0..9 {
            hard.choice(&format!("k{part}p{pigeon}"), &holes).unwrap();
        }
        for hole in &holes {
            let there: Vec<Lit> = (0..9)
                .map(|pigeon| hard.pick(&format!("k{part}p{pigeon}"), hole).unwrap())
                .collect();
            hard.rule(Rule::at_most(1, there)).unwrap();
        }
    }
    let audit = hard.audit(Limits::QUICK, 5);
    assert_eq!(
        (audit.parts(), audit.torn(), audit.unsettled()),
        (34, 0, 34)
    );
    assert!(!audit.holds());
    let (text, json) = (audit.text(), audit.json());
    assert_eq!(json["status"], "unsettled", "{text}");
    assert_eq!(json["not_settled"].as_array().map(Vec::len), Some(32));
    assert_eq!(json["not_settled"][1], "k1p0=h0");
    assert!(
        text.starts_with(
            "UNSETTLED: no part was found not to hold together, but 34 of the 34 could not be \
             settled within the limits ("
        ) && text.contains("in 34 parts): whether the host holds together is not known.")
            && text.ends_with("\"k31p0=h0\", and 2 more."),
        "{text}"
    );
    // With a part that does not hold beside them: it is shown, and the others are still
    // said not to be known.
    let a = hard.claim("a").unwrap();
    hard.known(a).unwrap();
    hard.known(!a).unwrap();
    let audit = hard.audit(Limits::QUICK, 5);
    assert_eq!(
        (audit.parts(), audit.torn(), audit.unsettled()),
        (35, 1, 34)
    );
    let (text, json) = (audit.text(), audit.json());
    assert_eq!(json["status"], "torn", "{text}");
    assert_eq!(json["shown"][0]["names"], json!(["a"]), "{text}");
    assert!(
        text.starts_with("TORN: 1 of the 35 parts does not hold together on its own ("),
        "{text}"
    );
    assert!(
        text.contains(
            "\n\nUNSETTLED: 34 more could not be settled within the limits: whether they hold \
             together is not known. Asking why of one of these reads its part, within the \
             limits of that call: \"k0p0=h0\", "
        ),
        "{text}"
    );
    // A host that is one part, read whole.
    let (whole, _) = Theory::parse(&json!({
        "known": ["a", "!b"],
        "rules": [{"if": ["a"], "then": ["b"]}, {"at_least": 0, "of": []}]
    }))
    .expect("a host");
    let audit = whole.audit(Limits::DEFAULT, 0);
    assert_eq!((audit.parts(), audit.torn()), (1, 1));
    assert_eq!(
        audit.text(),
        "TORN: what the host holds is one part, and it does not hold together (4 statements \
         and rules read).\n\nNOT SHOWN: 1 more part does not hold together. Asking why of one \
         of these reads its part: \"a\"."
    );
    let audit = whole.audit(Limits::DEFAULT, 1);
    assert!(
        audit
            .text()
            .contains("\n\nPART 1 of 1, 4 statements and rules about \"a\", \"b\":\nCONTRADICTION"),
        "{}",
        audit.text()
    );
    let (sound, _) = Theory::parse(&json!({"known": ["a"], "rules": [{"at_least": 0, "of": []}]}))
        .expect("a host");
    assert_eq!(
        sound.audit(Limits::DEFAULT, 5).text(),
        "HOLDS: every part holds together on its own (2 statements and rules read, in one part)."
    );
    // The same of a host that is one part and too hard for the limits, or that does not
    // hold: its claims and choices are counted, eight of them named, and its statements
    // are called by their own places.
    let mut request = pigeons(9);
    request["rules"]
        .as_array_mut()
        .expect("rules")
        .push(json!({"at_least": 0, "of": []}));
    let (hard, _) = Theory::parse(&request).expect("a host");
    let audit = hard.audit(Limits::QUICK, 5);
    assert_eq!((audit.parts(), audit.torn(), audit.unsettled()), (1, 0, 1));
    assert!(!audit.holds());
    assert_eq!(audit.json()["status"], "unsettled");
    assert_eq!(audit.json()["not_settled"], json!(["p0=h0"]));
    assert!(
        audit.text().starts_with(
            "UNSETTLED: no part was found not to hold together, but 1 of the 1 could not be \
             settled within the limits ("
        ) && audit
            .text()
            .ends_with("within the limits of that call: \"p0=h0\"."),
        "{}",
        audit.text()
    );
    let (wide, _) = Theory::parse(&json!({
        "known": ["a0", "a1", "a2", "a3", "a4", "a5", "a6", "a7", "a8", "!a9"],
        "rules": [{"at_least": 0, "of": []}, {"if": ["a8"], "then": ["a9"]}]
    }))
    .expect("a host");
    let audit = wide.audit(Limits::DEFAULT, 1);
    let shown = &audit.json()["shown"][0];
    assert_eq!(
        (&shown["named"], &shown["statements"]),
        (&json!(10), &json!(12))
    );
    assert_eq!(shown["names"].as_array().map(Vec::len), Some(8));
    assert_eq!(shown["ask"], "a0");
    let places: Vec<u64> = shown["answer"]["conflict"]["items"]
        .as_array()
        .expect("a conflict")
        .iter()
        .map(|item| item["id"].as_u64().expect("a place"))
        .collect();
    assert_eq!(places, [8, 9, 11], "{}", audit.text());
    assert!(
        audit.text().contains(
            "about \"a0\", \"a1\", \"a2\", \"a3\", \"a4\", \"a5\", \"a6\", \"a7\", and 2 more:"
        ),
        "{}",
        audit.text()
    );
}

/// What an audit costs on a large host: the figures of
/// `docs/harnais-raisonnement-verifie.md`. `cargo test --release -p this-inert-generator
/// audit_scale -- --ignored --nocapture`.
#[test]
#[ignore = "measures time; run by hand"]
fn audit_scale() {
    use std::time::Instant;
    let ms = |from: Instant| from.elapsed().as_secs_f64() * 1e3;
    let alone = Query {
        why: vec![],
        repairs: 1,
        consequences: false,
    };
    for (n, part, torn) in [
        (10_000usize, 10usize, 0usize),
        (10_000, 10, 50),
        (100_000, 10, 0),
        (100_000, 10, 50),
        (100_000, 1_000, 0),
    ] {
        let host = host_in_parts(n, part, torn);
        let middle = |run: &dyn Fn() -> f64| {
            let mut times: Vec<f64> = (0..5).map(|_| run()).collect();
            times.sort_by(|a, b| a.total_cmp(b));
            times[2]
        };
        let whole = middle(&|| {
            let start = Instant::now();
            let _ = host.resolve(&alone, Limits::DEFAULT);
            ms(start)
        });
        let audited = middle(&|| {
            let start = Instant::now();
            let _ = host.audit(Limits::DEFAULT, 5);
            ms(start)
        });
        let audit = host.audit(Limits::DEFAULT, 5);
        let status = host.resolve(&alone, Limits::DEFAULT).status();
        println!(
            "{n} claims, parts of {part}, {}: whole {whole:.1} ms ({status:?}, one conflict \
             at most) | audit {audited:.1} ms ({} parts, {} torn, {} unsettled, 5 shown at most)",
            if torn > 0 {
                "one in fifty torn"
            } else {
                "sound"
            },
            audit.parts(),
            audit.torn(),
            audit.unsettled(),
        );
    }
}

/// What a call costs when the claim it asks about rests on one the host rules out, as `n`
/// others do, each with an assumption of its own: in chains of `depth`, the first of each
/// resting on the claim ruled out. Cut at what the host states, they are one part, read
/// whole by every call; a claim that rules give links nothing, and the call reads what
/// its own claim follows from.
#[cfg(feature = "harness")]
#[test]
#[ignore = "measures time; run by hand"]
fn refuted_scale() {
    use std::time::Instant;
    let ms = |from: Instant| from.elapsed().as_secs_f64() * 1e3;
    let timed = |tool: &ResolveTool, call: &Value, runs: usize| -> (f64, f64, Value) {
        let from = Instant::now();
        let first = tool.run(call);
        let first_ms = ms(from);
        let mut times: Vec<f64> = (0..runs)
            .map(|_| {
                let from = Instant::now();
                let _ = tool.run(call);
                ms(from)
            })
            .collect();
        times.sort_by(|a, b| a.total_cmp(b));
        let read = scope_of(&first).map_or(Value::Null, |scope| scope["read"].clone());
        (first_ms, times[runs / 2], read)
    };
    for (n, depth) in [
        (1_000usize, 1usize),
        (10_000, 1),
        (100_000, 1),
        (10_000, 10),
        (100_000, 10),
    ] {
        let mut t = Theory::new();
        let seen = t.claim("seen").unwrap();
        let base = t.claim("base").unwrap();
        t.known(seen).unwrap();
        t.rule(Rule::never([seen, base])).unwrap();
        t.assume(base, 5).unwrap();
        for chain in 0..n / depth {
            let mut on = base;
            for k in 0..depth {
                let d = t.claim(&format!("d{chain}_{k}")).unwrap();
                t.assume(d, 5).unwrap();
                t.rule(Rule::when([d]).then([on])).unwrap();
                on = d;
            }
        }
        let from = Instant::now();
        let parts = super::focus::Parts::of(&t);
        let cut = ms(from);
        let from = Instant::now();
        let judged = parts.judge(&t, None, Limits::DEFAULT);
        let judging = ms(from);
        assert!(judged.open.is_empty());
        let call = json!({"why": [format!("!d7_{}", depth - 1)]});
        let tool = ResolveTool::over(t.clone());
        let (first, then, read) = timed(&tool, &call, 9);
        // And why the claim ruled out is so: what follows from it is not read.
        let (_, hub, hub_read) = timed(&tool, &json!({"why": ["!base"]}), 9);
        let stated = ResolveTool::over(t.clone()).cut_at_what_is_stated();
        let (first_stated, then_stated, read_stated) = timed(&stated, &call, 3);
        println!(
            "{n} claims in chains of {depth} resting on a claim ruled out: cut {cut:.1} ms, \
             judged {judging:.1} ms ({} torn of {} parts); first call {first:.1} ms, then \
             {then:.3} ms a call that reads {read} of the host's {}; why the claim ruled out \
             is so, {hub:.3} ms and {hub_read} read. Cut at what is stated: \
             first call {first_stated:.1} ms, then {then_stated:.2} ms a call that reads \
             {read_stated}",
            judged.torn.len(),
            parts.stated().count(),
            t.size(),
        );
    }
}
