//! The discrete logarithm on small elliptic curves, measured against the solver:
//! given `P` and `Q = kP` over `F_p`, find `k`.
//!
//! ```text
//! cargo run --release -p this-inert-generator --example ecdlp -- run smoke
//! cargo run --release -p this-inert-generator --example ecdlp -- run --encoding circuit quick
//! ecdlp list   [<suite>] [--encoding table|circuit]
//! ecdlp run    [<suite>] [--encoding table|circuit]
//!              [--rules activity,lookahead:16,turns:16] [--steps <n>]
//!              [--seeds 0,1,2,3,4] [--xor] [--vivify off|fixed|adaptive] [--no-probe]
//! ```
//!
//! Two encodings of the same problem. `table` (the default) writes baby-step
//! giant-step as clauses (see `curve.rs`): the tables are written out, so
//! encoding alone costs what the BSGS table costs, and the last column times
//! plain BSGS on the same instance for scale. What is measured is what the
//! search adds. `circuit` is the baseline with no precomputation: double-and-add
//! from the top bit of `k`, the slope of every step an unknown, arithmetic
//! mod `p` as boolean circuits. The formula stays polynomial, so the search
//! alone is measured — and it breaks far earlier.
//!
//! Suites depend on the encoding. Table: `smoke` (12 and 16 bits), `quick`
//! (the default: 12, 16, 18, 20), `full` (up to 22). Circuit: `smoke` (6 bits),
//! `quick` (6, 7, 8), `full` (6 to 12). Either way, bit sizes with commas
//! between work too (`run 12,20`). Instances are planted from fixed seeds —
//! the same curve and secret on every machine — and rejected when a smaller
//! secret reaches the same `Q`; circuit instances also require the planted
//! double-and-add path to stay generic, since the circuit has no case for the
//! point at infinity. Every `k` read from a model is checked on the curve
//! itself (`kP == Q`) and against the planted secret; a disagreement, or a
//! refutation of a satisfiable instance, ends the program with status 1. A run
//! stops at `--steps` units of the solver's own work count, not at a time.
//!
//! Honest reach, measured on a shared two-core machine. Table: 22 bits solved
//! by `turns` in about 75 s, 24 bits not solved; the cost grows by roughly
//! 2.5x per bit, so 32 bits would take days. Circuit: 9 bits solved (`turns`
//! in about 40 s, `activity` in about 66 s), 10 bits unknown at the default
//! step cap for every rule; the full baseline table is in
//! `docs/solveur-ecdlp.md`. This is a bench on an algebraic problem, not a
//! cryptographic tool: a real 256-bit curve is out of reach of either
//! encoding.
//!
//! `--seeds` plants several instances per size (comma-separated, default
//! just seed 0, the historical instance of every published table; any other
//! seed draws another secret the same way, with the same rejections). One
//! instance per size cannot tell an increment from trajectory noise; the
//! multi-seed bench in `docs/solveur-ecdlp.md` is run that way, one
//! invocation per size so each size keeps its own step cap.
//!
//! Switches measure the solver increments against that baseline on the
//! same instances: `--xor` keeps the parities the clauses spell out as
//! parities (`Options::detect_xors`, off unless asked), and `--vivify`
//! picks the learned-clause vivification schedule (`Options::vivify`:
//! `adaptive` by default, `fixed` the historical schedule, `off` none;
//! `--no-vivify` is `off`). The last column is what the rounds did:
//! clauses tested / shortened / literals removed / steps spent / rounds.
//! `--no-probe` turns bounded probing off (`Options::probe`, on by default):
//! variables tried both ways, facts proved, steps spent, rounds.
mod curve;

use std::time::Instant;
use this_inert_generator::cdcl_open::{
    Branching, Budget, Options, Vivify, Witness, model_satisfies, solve, solve_by_turns,
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Encoding {
    Table,
    Circuit,
}

impl Encoding {
    fn instance(self, bits: usize, seed: u64) -> curve::Instance {
        match self {
            Encoding::Table => curve::instance_seeded(bits, seed),
            Encoding::Circuit => curve::circuit_instance_seeded(bits, seed),
        }
    }

    fn formula(self, instance: &curve::Instance) -> curve::Formula {
        match self {
            Encoding::Table => curve::formula(instance),
            Encoding::Circuit => curve::circuit_formula(instance),
        }
    }
}

#[derive(Clone, Copy)]
enum Rule {
    One(Branching),
    Turns(Branching),
}

fn rule(text: &str) -> Result<Rule, String> {
    let width = |rule: &str| {
        text.strip_prefix(rule)
            .and_then(|width| width.parse().ok())
            .map(|width| Branching::Lookahead { width })
    };
    match text {
        "activity" => Ok(Rule::One(Branching::Activity)),
        "residual" => Ok(Rule::One(Branching::Residual)),
        _ => width("lookahead:")
            .map(Rule::One)
            .or(width("turns:").map(Rule::Turns))
            .ok_or(format!("unknown rule: {text}")),
    }
}

fn suite(text: &str, encoding: Encoding) -> Result<Vec<usize>, String> {
    match (encoding, text) {
        (Encoding::Table, "smoke") => Ok(vec![12, 16]),
        (Encoding::Table, "quick") => Ok(vec![12, 16, 18, 20]),
        (Encoding::Table, "full") => Ok(vec![12, 16, 18, 20, 22]),
        (Encoding::Circuit, "smoke") => Ok(vec![6]),
        (Encoding::Circuit, "quick") => Ok(vec![6, 7, 8]),
        (Encoding::Circuit, "full") => Ok((6..=12).collect()),
        _ => text
            .split(',')
            .map(|size| {
                size.parse::<usize>()
                    .map_err(|_| format!("unknown suite or size: {text}"))
            })
            .collect(),
    }
}

fn main() -> Result<(), String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut command = "run";
    let mut encoding = Encoding::Table;
    let mut suite_text: Option<String> = None;
    let mut rules = vec![
        ("activity".to_string(), Rule::One(Branching::Activity)),
        (
            "lookahead:16".to_string(),
            Rule::One(Branching::Lookahead { width: 16 }),
        ),
        (
            "turns:16".to_string(),
            Rule::Turns(Branching::Lookahead { width: 16 }),
        ),
    ];
    let mut steps: Option<u64> = None;
    let mut seeds = vec![0u64];
    let mut xor = false;
    let mut probe = true;
    let mut vivify = Vivify::Adaptive;
    let mut rest = args.iter();
    while let Some(arg) = rest.next() {
        match arg.as_str() {
            "list" | "run" => command = if arg == "list" { "list" } else { "run" },
            "--encoding" => {
                encoding = match rest.next().map(String::as_str) {
                    Some("table") => Encoding::Table,
                    Some("circuit") => Encoding::Circuit,
                    other => {
                        return Err(format!(
                            "unknown encoding: {} (table or circuit)",
                            other.unwrap_or("<missing>")
                        ));
                    }
                };
            }
            "--rules" => {
                let list = rest.next().ok_or("--rules takes a list")?;
                rules = list
                    .split(',')
                    .map(|name| Ok((name.to_string(), rule(name)?)))
                    .collect::<Result<_, String>>()?;
            }
            "--seeds" => {
                let list = rest.next().ok_or("--seeds takes a list")?;
                seeds = list
                    .split(',')
                    .map(|seed| {
                        seed.parse::<u64>()
                            .map_err(|_| format!("unknown seed: {seed}"))
                    })
                    .collect::<Result<_, String>>()?;
            }
            "--xor" => xor = true,
            "--probe" => probe = true,
            "--no-probe" => probe = false,
            "--no-vivify" => vivify = Vivify::Off,
            "--vivify" => {
                vivify = match rest.next().map(String::as_str) {
                    Some("off") => Vivify::Off,
                    Some("fixed") => Vivify::Fixed,
                    Some("adaptive") => Vivify::Adaptive,
                    other => {
                        return Err(format!(
                            "unknown vivify schedule: {} (off, fixed or adaptive)",
                            other.unwrap_or("<missing>")
                        ));
                    }
                };
            }
            "--steps" => {
                steps = Some(
                    rest.next()
                        .and_then(|n| n.parse().ok())
                        .ok_or("--steps takes a number")?,
                );
            }
            other => suite_text = Some(other.to_string()),
        }
    }
    let sizes = suite(suite_text.as_deref().unwrap_or("quick"), encoding)?;
    // One cap for both encodings: the one the published tables in
    // docs/solveur-ecdlp.md were measured under.
    let steps = steps.unwrap_or(20_000_000_000);

    if command == "list" {
        for bits in sizes {
            for &seed in &seeds {
                let instance = encoding.instance(bits, seed);
                let formula = encoding.formula(&instance);
                println!(
                    "ecdlp-{bits} seed={} p={} k={} vars={} clauses={}",
                    instance.seed,
                    instance.p,
                    instance.k,
                    formula.vars,
                    formula.clauses.len()
                );
            }
        }
        return Ok(());
    }

    // Brute force is only a meaningful scale at the circuit sizes; the table
    // output keeps the columns its published table has.
    let brute_column = encoding == Encoding::Circuit;
    if brute_column {
        println!(
            "| bits | seed | p | vars | clauses | rule | verdict | conflicts | steps | ms | brute ms | bsgs ms | viv tested/short/removed/steps/rounds | probe vars/facts/steps/rounds |"
        );
        println!("|---:|---:|---:|---:|---:|---|---|---:|---:|---:|---:|---:|");
    } else {
        println!(
            "| bits | seed | p | vars | clauses | rule | verdict | conflicts | steps | ms | bsgs ms | viv tested/short/removed/steps/rounds | probe vars/facts/steps/rounds |"
        );
        println!("|---:|---:|---:|---:|---:|---|---|---:|---:|---:|---:|");
    }
    for bits in sizes {
        for &seed in &seeds {
            let instance = encoding.instance(bits, seed);
            let formula = encoding.formula(&instance);
            // Plain BSGS on the same instance, for scale.
            let start = Instant::now();
            let bsgs_k = curve::smallest_k(&instance);
            let bsgs_ms = start.elapsed().as_secs_f64() * 1000.0;
            if bsgs_k != Some(instance.k) {
                return Err(format!(
                    "BSGS disagrees with the planted secret at {bits} bits"
                ));
            }
            // Repeated addition is a scale only while it stays cheap.
            let brute_ms = if brute_column && bits <= 16 {
                let start = Instant::now();
                let brute_k = curve::brute_k(&instance);
                let brute_ms = start.elapsed().as_secs_f64() * 1000.0;
                if brute_k != Some(instance.k) {
                    return Err(format!(
                        "brute force disagrees with the planted secret at {bits} bits"
                    ));
                }
                Some(brute_ms)
            } else {
                None
            };
            for (name, rule) in &rules {
                let budget = Budget {
                    conflicts: u64::MAX / 4,
                    decisions: u64::MAX / 4,
                    propagations: u64::MAX / 4,
                    steps,
                };
                let options = |branching| Options {
                    branching,
                    vivify,
                    probe,
                    detect_xors: xor,
                    ..Options::default()
                };
                let start = Instant::now();
                let attempt = match rule {
                    Rule::One(branching) => {
                        solve(formula.vars, &formula.clauses, budget, options(*branching))
                    }
                    Rule::Turns(reads) => {
                        solve_by_turns(formula.vars, &formula.clauses, budget, options(*reads))
                    }
                }
                .map_err(|e| format!("{e:?}"))?;
                let ms = start.elapsed().as_secs_f64() * 1000.0;
                let verdict = match &attempt.witness {
                    Witness::Model(model) => {
                        if !model_satisfies(&formula.clauses, &[], model) {
                            return Err(format!("model does not replay at {bits} bits, {name}"));
                        }
                        let k = formula.read_k(model);
                        if curve::mul(instance.p, instance.a, k, Some(instance.base))
                            != Some(instance.q)
                        {
                            return Err(format!("k read from the model is wrong at {bits} bits"));
                        }
                        if k != instance.k {
                            return Err(format!(
                                "k={k} reaches Q but is not the planted secret at {bits} bits"
                            ));
                        }
                        "solved"
                    }
                    Witness::Refuted { .. } => {
                        return Err(format!(
                            "satisfiable instance refuted at {bits} bits, {name}"
                        ));
                    }
                    Witness::Unknown => "unknown (steps)",
                };
                let brute = match (brute_column, brute_ms) {
                    (false, _) => String::new(),
                    (true, Some(ms)) => format!(" {ms:.2} |"),
                    (true, None) => " — |".to_string(),
                };
                let m = &attempt.metrics;
                println!(
                    "| {bits} | {} | {} | {} | {} | {name} | {verdict} | {} | {} | {ms:.1} |{brute} {bsgs_ms:.2} | {}/{}/{}/{}/{} | {}/{}/{}/{} |",
                    instance.seed,
                    instance.p,
                    formula.vars,
                    formula.clauses.len(),
                    m.conflicts,
                    m.steps,
                    m.vivify_tested,
                    m.vivified,
                    m.vivify_removed,
                    m.vivify_steps,
                    m.vivify_rounds,
                    m.probed,
                    m.probe_facts,
                    m.probe_steps,
                    m.probe_rounds,
                );
            }
        }
    }
    Ok(())
}
