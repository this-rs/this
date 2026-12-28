//! `cdcl_open` behind the command line of the lab's historical SAT bench, so that a replay
//! of its frozen manifest (17 formulas, conflict caps 128, 512, 2 048 and 8 192) compares
//! like with like: same protocol, same limits and same stop rule as the bench's own engines.
//!
//! ```text
//! cargo build --release -p this-inert-generator --example sat_bench_engine
//! sat_bench_engine <input.cnf> <proof.rup> <conflict cap> cover
//! ```
//!
//! stdout: `sat|unsat|unresolved <decisions> <conflicts> <propagations> -1 -1`, then the
//! model as `0`/`1` on a second line; stderr: `cover_groups=0 cover_picks=0 steps=<n>
//! tries=<n>`. A refutation is written to the proof file as RUP lines, for any RUP checker.
//!
//! `CDCL_OPEN_BRANCHING` picks the rule: `activity` (default), `residual` or `lookahead:<n>`.
//!
//! Besides the cap, the limits are those of the bench engines: 150 000 decisions, 500 000
//! propagations, 100 000 000 steps, 750 000 proof literals. Their kernel stops as soon as the
//! conflict count reaches the cap, so a model found after the last allowed conflict is
//! reported `unresolved` here too.
use std::io::Write;
use this_inert_generator::cdcl_open::{Branching, Budget, Options, Vivify, Witness, solve};

fn branching() -> Result<Branching, String> {
    let rule = std::env::var("CDCL_OPEN_BRANCHING").unwrap_or_default();
    match rule.as_str() {
        "" | "activity" => Ok(Branching::Activity),
        "residual" => Ok(Branching::Residual),
        other => other
            .strip_prefix("lookahead:")
            .and_then(|width| width.parse().ok())
            .map(|width| Branching::Lookahead { width })
            .ok_or(format!("unknown CDCL_OPEN_BRANCHING: {other}")),
    }
}

fn dimacs(text: &str) -> Result<(usize, Vec<Vec<i32>>), String> {
    let mut lines = text
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('c'));
    let header: Vec<&str> = lines
        .next()
        .ok_or("no header")?
        .split_whitespace()
        .collect();
    let [_, _, vars, count] = header[..] else {
        return Err("bad header".into());
    };
    if header[..2] != ["p", "cnf"] {
        return Err("bad header".into());
    }
    let vars: usize = vars.parse().map_err(|_| "bad header")?;
    let count: usize = count.parse().map_err(|_| "bad header")?;
    let (mut clauses, mut clause) = (vec![], vec![]);
    for word in lines.flat_map(str::split_whitespace) {
        match word.parse::<i32>().map_err(|_| "bad literal")? {
            0 => clauses.push(std::mem::take(&mut clause)),
            l => clause.push(l),
        }
    }
    if clauses.len() != count || !clause.is_empty() {
        return Err("clause count does not match the header".into());
    }
    Ok((vars, clauses))
}

fn run() -> Result<(), String> {
    let args: Vec<String> = std::env::args().collect();
    let [_, input, proof, cap, mode] = &args[..] else {
        return Err("usage: sat_bench_engine <input.cnf> <proof.rup> <conflict cap> cover".into());
    };
    if mode != "cover" {
        return Err(format!("unsupported mode: {mode}"));
    }
    let cap: u64 = cap.parse().map_err(|_| "bad conflict cap")?;
    let text = std::fs::read_to_string(input).map_err(|e| e.to_string())?;
    let (vars, clauses) = dimacs(&text)?;
    let budget = Budget {
        conflicts: cap,
        decisions: 150_000,
        propagations: 500_000,
        steps: 100_000_000,
    };
    let options = Options {
        seed: 0,
        proof_literals: 750_000,
        branching: branching()?,
        vivify: Vivify::Adaptive,
        probe: false,
        detect_xors: false,
    };
    let attempt = solve(vars, &clauses, budget, options).map_err(|e| format!("{e:?}"))?;
    let m = attempt.metrics;
    let mut lemmas = String::new();
    let (status, model) = match attempt.witness {
        Witness::Model(bits) if m.conflicts < cap => ("sat", Some(bits)),
        Witness::Model(_) | Witness::Unknown => ("unresolved", None),
        Witness::Refuted { lemmas: steps, .. } => {
            for step in steps.ok_or("no proof")? {
                for l in step {
                    lemmas.push_str(&format!("{l} "));
                }
                lemmas.push_str("0\n");
            }
            ("unsat", None)
        }
    };
    std::fs::write(proof, lemmas).map_err(|e| e.to_string())?;
    let mut out = std::io::stdout().lock();
    let line = format!(
        "{status} {} {} {} -1 -1",
        m.decisions, m.conflicts, m.propagations
    );
    writeln!(out, "{line}").map_err(|e| e.to_string())?;
    if let Some(bits) = model {
        let bits: Vec<&str> = bits.iter().map(|&b| if b { "1" } else { "0" }).collect();
        writeln!(out, "{}", bits.join(" ")).map_err(|e| e.to_string())?;
    }
    eprintln!(
        "cover_groups=0 cover_picks=0 steps={} tries={}",
        m.steps, m.tries
    );
    Ok(())
}

fn main() {
    if let Err(e) = run() {
        eprintln!("{e}");
        std::process::exit(2);
    }
}
