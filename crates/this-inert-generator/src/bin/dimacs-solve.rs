//! Minimal DIMACS CLI over `cdcl_open::solve_by_turns`.
//!
//! Usage: `dimacs-solve [--steps N] [--seed N] <file.cnf | ->`
//!
//! Output follows the SAT-competition convention: `c` comment lines
//! (instance size, counters, wall time), one `s SATISFIABLE` /
//! `s UNSATISFIABLE` / `s UNKNOWN` line, and a `v` model line when
//! satisfiable. Both verdicts are replayed before they are printed:
//! the model against the clauses, the refutation lemma by lemma with
//! plain unit propagation ([`rup_refutes`], sharing no code with the
//! search). A witness that does not replay is an internal error, never
//! a verdict. Exit codes: 10 SAT, 20 UNSAT, 0 UNKNOWN,
//! 2 usage or malformed input.
//!
//! By default the search runs to a verdict (the CLI convention);
//! `--steps N` bounds it, and a bound search ends `s UNKNOWN`.
//! The library itself stays bounded: the budget is always explicit.

use std::io::Read;
use std::process::ExitCode;
use std::time::Instant;

use this_inert_generator::cdcl_open::{
    Budget, Options, Witness, model_satisfies, rup_refutes, solve_by_turns,
};
use this_inert_generator::dimacs;

fn main() -> ExitCode {
    let mut steps: u64 = 1 << 62;
    let mut seed: u64 = 0;
    let mut path: Option<String> = None;
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--steps" => match args.next().and_then(|v| v.parse().ok()) {
                Some(v) => steps = v,
                None => return usage("--steps needs a number"),
            },
            "--seed" => match args.next().and_then(|v| v.parse().ok()) {
                Some(v) => seed = v,
                None => return usage("--seed needs a number"),
            },
            "-h" | "--help" => return usage(""),
            _ if path.is_none() => path = Some(arg),
            _ => return usage("one instance at a time"),
        }
    }
    let Some(path) = path else {
        return usage("missing instance path");
    };

    let text = if path == "-" {
        let mut buf = String::new();
        match std::io::stdin().read_to_string(&mut buf) {
            Ok(_) => buf,
            Err(e) => {
                eprintln!("dimacs-solve: reading stdin: {e}");
                return ExitCode::from(2);
            }
        }
    } else {
        match std::fs::read_to_string(&path) {
            Ok(t) => t,
            Err(e) => {
                eprintln!("dimacs-solve: reading {path}: {e}");
                return ExitCode::from(2);
            }
        }
    };

    let instance = match dimacs::parse(&text) {
        Ok(d) => d,
        Err(e) => {
            eprintln!("dimacs-solve: {path}: {e}");
            return ExitCode::from(2);
        }
    };
    println!(
        "c {} vars, {} clauses",
        instance.vars,
        instance.clauses.len()
    );

    let budget = Budget {
        conflicts: u64::MAX,
        decisions: u64::MAX,
        propagations: u64::MAX,
        steps,
    };
    let started = Instant::now();
    let attempt = solve_by_turns(
        instance.vars,
        &instance.clauses,
        budget,
        Options {
            seed,
            // The proof log stays on so an UNSAT verdict can be replayed
            // before it is printed, at the same generous bound as the
            // default step budget.
            proof_literals: 1 << 62,
            ..Options::default()
        },
    );
    let elapsed = started.elapsed();
    let attempt = match attempt {
        Ok(a) => a,
        Err(e) => {
            eprintln!("dimacs-solve: solver refused the instance: {e:?}");
            return ExitCode::from(2);
        }
    };
    let m = attempt.metrics;
    println!(
        "c conflicts {} decisions {} propagations {} steps {} restarts {}",
        m.conflicts, m.decisions, m.propagations, m.steps, m.restarts
    );
    println!("c time_ms {:.3}", elapsed.as_secs_f64() * 1000.0);

    match attempt.witness {
        Witness::Model(model) => {
            if !model_satisfies(&instance.clauses, &[], &model) {
                eprintln!("dimacs-solve: internal error, model does not satisfy the clauses");
                return ExitCode::from(2);
            }
            println!("s SATISFIABLE");
            let mut line = String::from("v");
            for (i, value) in model.iter().enumerate() {
                let var = i as i64 + 1;
                line.push_str(&format!(" {}", if *value { var } else { -var }));
            }
            line.push_str(" 0");
            println!("{line}");
            ExitCode::from(10)
        }
        Witness::Refuted { core, lemmas } => {
            let Some(lemmas) = lemmas else {
                eprintln!("dimacs-solve: internal error, refutation without a proof log");
                return ExitCode::from(2);
            };
            if rup_refutes(instance.vars, &instance.clauses, &core, &lemmas, 1 << 62) != Some(true)
            {
                eprintln!("dimacs-solve: internal error, refutation does not replay");
                return ExitCode::from(2);
            }
            println!("c refutation replayed: {} RUP lemmas", lemmas.len());
            println!("s UNSATISFIABLE");
            ExitCode::from(20)
        }
        Witness::Unknown => {
            println!("s UNKNOWN");
            ExitCode::SUCCESS
        }
    }
}

fn usage(why: &str) -> ExitCode {
    if !why.is_empty() {
        eprintln!("dimacs-solve: {why}");
    }
    eprintln!("usage: dimacs-solve [--steps N] [--seed N] <file.cnf | ->");
    ExitCode::from(2)
}
