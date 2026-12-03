//! Generator for the localhost-only browser regression. Uses production rewriting,
//! not a JavaScript reimplementation of the boundary. Input is synthetic test HTML.
use std::io::{self, Read};
use this_ui::views::html::{HtmlArtifact, sandbox_artifact};

fn main() {
    let mut input = String::new();
    io::stdin().read_to_string(&mut input).unwrap();
    let bytes = input.into_bytes();
    let served = this_ui::views::html::rewrite_served("ui/fixture.html", bytes.clone())
        .expect("synthetic HTML fixture");
    let served = String::from_utf8(served).unwrap();
    let wrapped = sandbox_artifact(
        "ui/fixture.html",
        HtmlArtifact {
            bytes: bytes.clone(),
            webassembly: false,
        },
    )
    .unwrap();
    // This generator is the fixture's HOST. It explicitly admits only the synthetic
    // bytes received on stdin; the module has no channel for choosing this flag.
    let admitted = sandbox_artifact(
        "ui/fixture.html",
        HtmlArtifact {
            bytes,
            webassembly: true,
        },
    )
    .unwrap();
    println!(
        "{}",
        serde_json::json!({"direct": served, "relay": wrapped, "admitted": admitted})
    );
}
