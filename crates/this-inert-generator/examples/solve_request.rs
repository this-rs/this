//! Answer a `solve_constraints` request read from a file:
//! `cargo run --release -p this-inert-generator --features harness --example solve_request --
//! crates/this-inert-generator/examples/requests/cave.json [seed]`
use serde_json::Value;
use std::time::Instant;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1);
    let path = args.next().ok_or("give the path of a request")?;
    let mut request: Value = serde_json::from_str(&std::fs::read_to_string(path)?)?;
    if let Some(seed) = args.next() {
        request["seed"] = Value::from(seed.parse::<u64>()?);
    }
    let start = Instant::now();
    let outcome = this_inert_generator::constraints::run(&request);
    println!("{}\n({:?})", outcome.text, start.elapsed());
    Ok(())
}
