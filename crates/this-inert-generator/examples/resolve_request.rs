//! Answer a request of claims read from a file, or from standard input: the text a model
//! would read, or with `--json` the data a host would store.
//!
//! ```text
//! cargo run -q -p this-inert-generator --example resolve_request -- \
//!     crates/this-inert-generator/examples/claims/door.json
//! ```
//!
//! With `--audit`, the request is read as what a host holds, and what comes back is where
//! it does not hold together, part by part ([`Theory::audit`]):
//!
//! ```text
//! cargo run -q -p this-inert-generator --example resolve_request -- --audit \
//!     crates/this-inert-generator/examples/claims/beliefs.json
//! ```
use std::io::Read;
use this_inert_generator::resolve::{Limits, Theory};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let json = args.iter().any(|a| a == "--json");
    let quick = args.iter().any(|a| a == "--quick");
    let audit = args.iter().any(|a| a == "--audit");
    let mut raw = String::new();
    match args.iter().find(|a| !a.starts_with("--")) {
        Some(path) => {
            raw = std::fs::read_to_string(path).unwrap_or_else(|e| fail(&format!("{path}: {e}")))
        }
        None => {
            std::io::stdin()
                .read_to_string(&mut raw)
                .unwrap_or_else(|e| fail(&e.to_string()));
        }
    }
    let request = serde_json::from_str(&raw).unwrap_or_else(|e| fail(&format!("not JSON: {e}")));
    let (theory, query) = Theory::parse(&request).unwrap_or_else(|e| fail(&e));
    let limits = if quick {
        Limits::QUICK
    } else {
        Limits::DEFAULT
    };
    if audit {
        // The first five parts that do not hold are shown in full.
        let audit = theory.audit(limits, 5);
        if json {
            println!("{:#}", audit.json());
        } else {
            println!("{}", audit.text());
        }
        return;
    }
    let answer = theory.resolve(&query, limits);
    if json {
        println!("{:#}", answer.json(&theory));
    } else {
        println!("{}", answer.text(&theory));
    }
}

fn fail(why: &str) -> ! {
    eprintln!("{why}");
    std::process::exit(2)
}
