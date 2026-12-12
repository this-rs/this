//! Real ViewBody + legacy host controls, rendered natively for the browser probe.
//! From crates/this-ui: cargo run --offline --example legacy_primary > /tmp/primary.html
//! Then: node scripts/test-legacy-primary.mjs /tmp/primary.html
#[cfg(not(target_arch = "wasm32"))]
#[path = "support/legacy_primary.rs"]
mod fixture;

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    println!("{}", fixture::document());
}

#[cfg(target_arch = "wasm32")]
fn main() {}
