//! The open solver measured on formulas it generates itself: same binary, same formulas,
//! same limit on any machine. Only the milliseconds depend on where it runs.
//!
//! ```text
//! cargo run --release -p this-inert-generator --example sat_families -- run quick
//! sat_families list   [<suite>]
//! sat_families run    [<suite>] [--rules activity,lookahead:16,turns:16] [--steps <n>]
//!              [--xor] [--vivify off|fixed|adaptive] [--no-probe]
//! sat_families dimacs <directory> [<suite>]
//! ```
//!
//! A suite is `smoke`, `quick` (the default), `full`, or formula names with commas between:
//! a name holds every parameter of its formula, so one line of a table can be run again
//! alone (`run pigeons-10-9,random3-250-4260-s3`).
//!
//! `run` prints one line per formula and rule, then one per family and rule. A run stops at
//! `--steps` units of the solver's own work count (2 000 000 000 by default), not at a time:
//! what is solved within the limit is the same everywhere. Every model is replayed on the
//! clauses. An answer that contradicts what the construction guarantees, or two rules that
//! disagree on a formula, end the program with status 1.
//!
//! `dimacs` writes the same formulas as files, for any other solver.
//!
//! Rules: `activity`, `residual`, `lookahead:<width>`, each one solver, and `turns:<width>`:
//! `solve_by_turns`, activity and that lookahead in turns. `run` takes the three of the line
//! above unless told otherwise. `--xor` keeps the parities the clauses spell out as
//! parities (`Options::detect_xors`, off unless asked); `--vivify` picks the
//! learned-clause vivification schedule (`Options::vivify`: `adaptive` by
//! default, `fixed` the historical schedule, `off` none, inert below its
//! given-clause threshold either way).
mod families;

use families::Formula;
use std::collections::BTreeMap;
use std::time::Instant;
use this_inert_generator::cdcl_open::{
    Branching, Budget, Metrics, Options, Vivify, Witness, model_satisfies, solve, solve_by_turns,
};

#[derive(Clone, Copy)]
enum Rule {
    /// One solver deciding by this rule.
    One(Branching),
    /// `solve_by_turns`: activity and this rule in turns.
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

struct Run {
    answer: Option<bool>,
    metrics: Metrics,
    ms: u128,
}

fn run(
    formula: &Formula,
    rule: Rule,
    steps: u64,
    xor: bool,
    vivify: Vivify,
    probe: bool,
) -> Result<Run, String> {
    let start = Instant::now();
    let budget = Budget {
        conflicts: u64::MAX,
        decisions: u64::MAX,
        propagations: u64::MAX,
        steps,
    };
    let options = |branching| Options {
        branching,
        vivify,
        probe,
        detect_xors: xor,
        ..Options::default()
    };
    let attempt = match rule {
        Rule::One(branching) => solve(formula.vars, &formula.clauses, budget, options(branching)),
        Rule::Turns(reads) => {
            solve_by_turns(formula.vars, &formula.clauses, budget, options(reads))
        }
    }
    .map_err(|e| format!("{}: {e:?}", formula.name))?;
    let answer = match attempt.witness {
        Witness::Model(model) => {
            if !model_satisfies(&formula.clauses, &[], &model) {
                return Err(format!("{}: the model breaks a clause", formula.name));
            }
            Some(true)
        }
        Witness::Refuted { .. } => Some(false),
        Witness::Unknown => None,
    };
    Ok(Run {
        answer,
        metrics: attempt.metrics,
        ms: start.elapsed().as_millis(),
    })
}

fn word(answer: Option<bool>) -> &'static str {
    match answer {
        Some(true) => "sat",
        Some(false) => "unsat",
        None => "-",
    }
}

fn measure(
    formulas: &[Formula],
    rules: &[(String, Rule)],
    steps: u64,
    xor: bool,
    vivify: Vivify,
    probe: bool,
) -> Result<(), String> {
    println!(
        "| formula | variables | clauses | rule | answer | conflicts | steps | ms | viv tested/short/removed/steps/rounds | probe vars/facts/steps/rounds |"
    );
    println!("|---|---:|---:|---|---|---:|---:|---:|");
    // Per family and rule: formulas, solved, milliseconds of the solved ones, of all.
    let mut families: BTreeMap<(String, usize), (u32, u32, u128, u128)> = BTreeMap::new();
    let mut wrong = vec![];
    for formula in formulas {
        let family = formula
            .name
            .split('-')
            .take(2)
            .collect::<Vec<_>>()
            .join("-");
        let mut settled = formula.expected;
        for (at, (name, rule)) in rules.iter().enumerate() {
            let run = run(formula, *rule, steps, xor, vivify, probe)?;
            println!(
                "| {} | {} | {} | {} | {} | {} | {} | {} | {}/{}/{}/{}/{} | {}/{}/{}/{} |",
                formula.name,
                formula.vars,
                formula.clauses.len(),
                name,
                word(run.answer),
                run.metrics.conflicts,
                run.metrics.steps,
                run.ms,
                run.metrics.vivify_tested,
                run.metrics.vivified,
                run.metrics.vivify_removed,
                run.metrics.vivify_steps,
                run.metrics.vivify_rounds,
                run.metrics.probed,
                run.metrics.probe_facts,
                run.metrics.probe_steps,
                run.metrics.probe_rounds
            );
            let sum = families.entry((family.clone(), at)).or_default();
            sum.0 += 1;
            sum.3 += run.ms;
            if let Some(answer) = run.answer {
                sum.1 += 1;
                sum.2 += run.ms;
                match settled {
                    Some(known) if known != answer => wrong.push(format!(
                        "{}: {name} answers {}, expected {}",
                        formula.name,
                        word(run.answer),
                        word(settled)
                    )),
                    _ => settled = Some(answer),
                }
            }
        }
    }
    println!();
    println!("| family | rule | solved | ms of the solved | ms of all |");
    println!("|---|---|---:|---:|---:|");
    for ((family, at), (count, solved, of_solved, of_all)) in &families {
        println!(
            "| {family} | {} | {solved}/{count} | {of_solved} | {of_all} |",
            rules[*at].0
        );
    }
    if wrong.is_empty() {
        Ok(())
    } else {
        Err(wrong.join("\n"))
    }
}

fn main() -> Result<(), String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut plain = vec![];
    let mut rules = ["activity", "lookahead:16", "turns:16"]
        .map(|name| Ok((name.to_string(), rule(name)?)))
        .into_iter()
        .collect::<Result<Vec<_>, String>>()?;
    let mut steps = 2_000_000_000u64;
    let mut xor = false;
    let mut probe = true;
    let mut vivify = Vivify::Adaptive;
    let mut words = args.iter();
    while let Some(word) = words.next() {
        match word.as_str() {
            "--rules" => {
                let list = words.next().ok_or("--rules needs a list")?;
                rules = list
                    .split(',')
                    .map(|name| Ok((name.to_string(), rule(name)?)))
                    .collect::<Result<_, String>>()?;
            }
            "--xor" => xor = true,
            "--probe" => probe = true,
            "--no-probe" => probe = false,
            "--no-vivify" => vivify = Vivify::Off,
            "--vivify" => {
                vivify = match words.next().map(String::as_str) {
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
                steps = words
                    .next()
                    .and_then(|n| n.parse().ok())
                    .ok_or("--steps needs a number")?;
            }
            other => plain.push(other),
        }
    }
    let suite = |name: Option<&&str>| {
        let name = name.copied().unwrap_or("quick");
        families::suite(name).ok_or(format!("unknown suite: {name}"))
    };
    match plain[..] {
        ["list", ..] => {
            println!("| formula | variables | clauses | guaranteed | fingerprint |");
            println!("|---|---:|---:|---|---|");
            for formula in suite(plain.get(1))? {
                println!(
                    "| {} | {} | {} | {} | {:016x} |",
                    formula.name,
                    formula.vars,
                    formula.clauses.len(),
                    word(formula.expected),
                    formula.fingerprint()
                );
            }
            Ok(())
        }
        ["run", ..] => measure(&suite(plain.get(1))?, &rules, steps, xor, vivify, probe),
        ["dimacs", directory, ..] => {
            for formula in suite(plain.get(2))? {
                let path = std::path::Path::new(directory).join(format!("{}.cnf", formula.name));
                std::fs::write(&path, formula.dimacs()).map_err(|e| format!("{path:?}: {e}"))?;
            }
            Ok(())
        }
        _ => Err("usage: sat_families list|run [suite] | dimacs <directory> [suite]".into()),
    }
}
