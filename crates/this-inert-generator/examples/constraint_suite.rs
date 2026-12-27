//! What `solve_constraints` settles within one call's budget, on 134 generated requests:
//! random 3-SAT near the threshold, vertex covers to minimise, 3-colourings near the
//! threshold and contradictory parities. The requests are the same on every run, so two
//! versions of the solver compare on the same ground; only the times depend on the machine.
//!
//! ```text
//! cargo run --release -p this-inert-generator --features harness --example constraint_suite
//! ```
use serde_json::{Value, json};
use std::collections::BTreeSet;
use std::time::Instant;
use this_inert_generator::constraints::Problem;

struct Rng(u64);

impl Rng {
    fn new(seed: u64) -> Self {
        let mut rng = Rng(seed);
        for _ in 0..9 {
            rng.below(2);
        }
        rng
    }
    fn below(&mut self, n: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 % n
    }
    fn distinct(&mut self, count: usize, n: u64) -> BTreeSet<u64> {
        let mut chosen = BTreeSet::new();
        while chosen.len() < count {
            chosen.insert(self.below(n));
        }
        chosen
    }
}

fn three_sat(n: u64, rng: &mut Rng) -> Value {
    let clauses: Vec<Value> = (0..n * 43 / 10)
        .map(|_| {
            let of: Vec<String> = rng
                .distinct(3, n)
                .iter()
                .map(|x| format!("{}x{x}", if rng.below(2) == 0 { "" } else { "!" }))
                .collect();
            json!({ "any": of })
        })
        .collect();
    json!({ "constraints": clauses })
}

fn cover(n: u64, rng: &mut Rng) -> Value {
    let edges: Vec<Value> = (0..n * 3)
        .map(|_| {
            let ends: Vec<String> = rng.distinct(2, n).iter().map(|v| format!("v{v}")).collect();
            json!({ "any": ends })
        })
        .collect();
    let all: Vec<String> = (0..n).map(|v| format!("v{v}")).collect();
    json!({"constraints": edges, "minimize": all})
}

fn colouring(n: u64, rng: &mut Rng) -> Value {
    let edges: Vec<Value> = (0..n * 232 / 100)
        .map(|_| {
            let ends: Vec<String> = rng.distinct(2, n).iter().map(|v| format!("v{v}")).collect();
            json!({ "all_different": ends })
        })
        .collect();
    let choices: Vec<Value> = (0..n)
        .map(|v| json!({"name": format!("v{v}"), "values": ["red", "green", "blue"]}))
        .collect();
    json!({"choices": choices, "constraints": edges})
}

fn parities(n: u64, rng: &mut Rng) -> Value {
    let sums: Vec<Value> = (0..n + 4)
        .map(|_| {
            let kind = if rng.below(2) == 0 { "odd" } else { "even" };
            let of: Vec<String> = rng.distinct(5, n).iter().map(|f| format!("f{f}")).collect();
            json!({ kind: of })
        })
        .collect();
    json!({ "constraints": sums })
}

fn main() {
    type Family = (
        &'static str,
        fn(u64, &mut Rng) -> Value,
        &'static [u64],
        u64,
    );
    let families: [Family; 4] = [
        ("3-sat", three_sat, &[120, 160, 200, 230], 12),
        ("cover", cover, &[40, 60, 90, 150], 8),
        ("3-colouring", colouring, &[60, 80, 100], 10),
        ("parities", parities, &[30, 45, 60, 100], 6),
    ];
    for (name, make, sizes, count) in families {
        for &n in sizes {
            let (mut solved, mut proved, mut smallest, mut open) = (0, 0, 0, 0);
            let (mut best, mut cost, mut total, mut worst) = (0, 0, 0f64, 0f64);
            for draw in 0..count {
                let request = make(n, &mut Rng::new(1_000 * n + draw + 1));
                let start = Instant::now();
                let problem = Problem::parse(&request).expect("a well-formed request");
                let answer = problem.solve();
                let took = start.elapsed().as_secs_f64();
                total += took;
                worst = worst.max(took);
                let json = answer.json(&problem);
                if answer.solved() {
                    solved += 1;
                } else if answer.impossible() {
                    proved += 1;
                    smallest += u32::from(json["conflicting"]["smallest"] == json!(true));
                } else {
                    open += 1;
                }
                cost += json["best"]["cost"].as_u64().unwrap_or(0);
                best += u32::from(json["best"]["proof"]["proved"] == json!(true));
            }
            println!(
                "{name:12} {n:3}: solved {solved:2}, impossible {proved:2} (smallest set \
                 {smallest:2}), open {open:2}; best proved {best}, cost {cost:4}; \
                 {total:6.2} s, worst {worst:.2} s"
            );
        }
    }
}
