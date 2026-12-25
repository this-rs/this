//! The whole route of the Harnais's proof boundary on one DIMACS file: matching argument,
//! parity argument, then the open solver by lookahead. The verdict printed is the one the
//! Harnais's own checker issues; nothing here trusts a stage.
//!
//! ```text
//! cargo build --release -p this-inert-generator --features harness --example sat_bench_route
//! sat_bench_route <input.cnf> <conflict budget>
//! ```
//!
//! stdout: `sat|unsat|unresolved|invalid <matching|parity|search|-> <conflicts> <steps>`.
use this_harness::constraint_proof::{Checked, Cnf};
use this_inert_generator::route::{Rule, solve_verified};

fn dimacs(text: &str) -> Result<Cnf, String> {
    let mut lines = text
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('c'));
    let header: Vec<&str> = lines
        .next()
        .ok_or("no header")?
        .split_whitespace()
        .collect();
    let ["p", "cnf", vars, count] = header[..] else {
        return Err("bad header".into());
    };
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
    Ok(Cnf { vars, clauses })
}

fn run() -> Result<(), String> {
    let args: Vec<String> = std::env::args().collect();
    let [_, input, conflicts] = &args[..] else {
        return Err("usage: sat_bench_route <input.cnf> <conflict budget>".into());
    };
    let conflicts: u32 = conflicts.parse().map_err(|_| "bad conflict budget")?;
    let text = std::fs::read_to_string(input).map_err(|e| e.to_string())?;
    let solved = solve_verified(&dimacs(&text)?, conflicts);
    let verdict = match solved.verdict {
        Checked::Satisfiable => "sat",
        Checked::Unsatisfiable => "unsat",
        Checked::Unknown => "unresolved",
        Checked::InvalidRequest | Checked::InvalidWitness => "invalid",
    };
    let rule = match solved.rule {
        Some(Rule::Matching) => "matching",
        Some(Rule::Parity) => "parity",
        Some(Rule::Search) => "search",
        None => "-",
    };
    println!(
        "{verdict} {rule} {} {}",
        solved.metrics.conflicts, solved.metrics.steps
    );
    Ok(())
}

fn main() {
    if let Err(e) = run() {
        eprintln!("{e}");
        std::process::exit(2);
    }
}
