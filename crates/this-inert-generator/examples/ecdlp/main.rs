//! The discrete logarithm on small elliptic curves, measured against the solver:
//! given `P` and `Q = kP` over `F_p`, find `k`.
//!
//! ```text
//! cargo run --release -p this-inert-generator --example ecdlp -- run smoke
//! ecdlp list   [<suite>]
//! ecdlp run    [<suite>] [--rules activity,lookahead:16,turns:16] [--steps <n>]
//! ```
//!
//! A suite is `smoke` (12 and 16 bits), `quick` (the default: 12, 16, 18, 20),
//! `full` (up to 22), or bit sizes with commas between (`run 12,20`). Instances
//! are planted from fixed seeds — the same curve and secret on every machine —
//! and rejected when a smaller secret reaches the same `Q`.
//!
//! The encoding is baby-step giant-step as clauses (see `curve.rs`): the tables
//! are written out, so encoding alone costs what the BSGS table costs, and the
//! last column times plain BSGS on the same instance for scale. What is measured
//! is what the search adds. Every `k` read from a model is checked on the curve
//! itself (`kP == Q`) and against the planted secret; a disagreement, or a
//! refutation of a satisfiable instance, ends the program with status 1. A run
//! stops at `--steps` units of the solver's own work count, not at a time.
//!
//! Honest reach, measured on a shared two-core machine: 22 bits solved by
//! `turns` in about 75 s, 24 bits not solved; the cost grows by roughly 2.5x
//! per bit, so 32 bits would take days. This is a bench on an algebraic
//! problem, not a cryptographic tool: a real 256-bit curve is out of reach.
mod curve;

use std::time::Instant;
use this_inert_generator::cdcl_open::{
    Branching, Budget, Options, Witness, model_satisfies, solve, solve_by_turns,
};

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

fn suite(text: &str) -> Result<Vec<usize>, String> {
    match text {
        "smoke" => Ok(vec![12, 16]),
        "quick" => Ok(vec![12, 16, 18, 20]),
        "full" => Ok(vec![12, 16, 18, 20, 22]),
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
    let mut sizes = suite("quick")?;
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
    let mut steps: u64 = 20_000_000_000;
    let mut rest = args.iter();
    while let Some(arg) = rest.next() {
        match arg.as_str() {
            "list" | "run" => command = if arg == "list" { "list" } else { "run" },
            "--rules" => {
                let list = rest.next().ok_or("--rules takes a list")?;
                rules = list
                    .split(',')
                    .map(|name| Ok((name.to_string(), rule(name)?)))
                    .collect::<Result<_, String>>()?;
            }
            "--steps" => {
                steps = rest
                    .next()
                    .and_then(|n| n.parse().ok())
                    .ok_or("--steps takes a number")?;
            }
            other => sizes = suite(other)?,
        }
    }

    if command == "list" {
        for bits in sizes {
            let instance = curve::instance(bits);
            let formula = curve::formula(&instance);
            println!(
                "ecdlp-{bits} p={} k={} vars={} clauses={}",
                instance.p,
                instance.k,
                formula.vars,
                formula.clauses.len()
            );
        }
        return Ok(());
    }

    println!("| bits | p | vars | clauses | rule | verdict | conflicts | steps | ms | bsgs ms |");
    println!("|---:|---:|---:|---:|---|---|---:|---:|---:|---:|");
    for bits in sizes {
        let instance = curve::instance(bits);
        let formula = curve::formula(&instance);
        // Plain BSGS on the same instance, for scale.
        let start = Instant::now();
        let bsgs_k = curve::smallest_k(&instance);
        let bsgs_ms = start.elapsed().as_secs_f64() * 1000.0;
        if bsgs_k != Some(instance.k) {
            return Err(format!(
                "BSGS disagrees with the planted secret at {bits} bits"
            ));
        }
        for (name, rule) in &rules {
            let budget = Budget {
                conflicts: u64::MAX / 4,
                decisions: u64::MAX / 4,
                propagations: u64::MAX / 4,
                steps,
            };
            let options = |branching| Options {
                branching,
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
            println!(
                "| {bits} | {} | {} | {} | {name} | {verdict} | {} | {} | {ms:.1} | {bsgs_ms:.2} |",
                instance.p,
                formula.vars,
                formula.clauses.len(),
                attempt.metrics.conflicts,
                attempt.metrics.steps,
            );
        }
    }
    Ok(())
}
