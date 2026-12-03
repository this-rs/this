//! Generator for the localhost-only browser regression. Uses production rewriting,
//! not a JavaScript reimplementation of the boundary. Input is synthetic test HTML.
use std::io::{self, Read};

fn main() {
    let mut input = String::new();
    io::stdin().read_to_string(&mut input).unwrap();
    let served = this_ui::views::html::rewrite_served("ui/fixture.html", input.into_bytes())
        .expect("synthetic HTML fixture");
    let served = String::from_utf8(served).unwrap();
    let wrapped = this_ui::views::html::sandbox_document(&served);
    println!(
        "{}",
        serde_json::json!({"direct": served, "relay": wrapped})
    );
}
