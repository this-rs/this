//! Replay an isolated page capture. No fake graph, permission or tool result.
//! Each line contains the actual request and WASM result before UI processing.
use serde_json::{Value, json};
use std::io::{self, BufRead};

fn main() -> Result<(), String> {
    let model = std::env::args_os()
        .nth(1)
        .ok_or("expected an authorized intent model file")?;
    let digest =
        this_brain::install_lab_intent_model(&std::fs::read(model).map_err(|e| e.to_string())?)?;
    let mut matched = 0;
    for line in io::stdin().lock().lines() {
        let pair: Value =
            serde_json::from_str(&line.map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
        let req = &pair["input"];
        if req["op"] != "turn" || req["require_graph"] != true || !req["actual_graph"].is_object() {
            return Err("expected verified isolated page turns".into());
        }
        let start = std::time::Instant::now();
        let actual = this_brain::lab_turn(req)?;
        let elapsed = start.elapsed().as_micros();
        let expected = &pair["output"];
        for key in [
            "act",
            "text",
            "world",
            "decision",
            "semantic",
            "descent",
            "records",
            "graph",
            "tool_request",
            "avatar_request",
            "turn_receipt",
            "text_metrics",
        ] {
            if actual[key] != expected[key] {
                return Err(format!("line {}, different {key}", matched + 1));
            }
        }
        matched += 1;
        println!(
            "{}",
            json!({"line":matched,"head":actual["graph"]["digest"],"act":actual["act"],"native_us":elapsed})
        );
    }
    if matched == 0 {
        return Err("no turns".into());
    }
    eprintln!("Matched {matched} turns with model {digest}");
    Ok(())
}
