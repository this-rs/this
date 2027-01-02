#!/usr/bin/env bash
# Reuse only the durable training panel created by allocation-fit or allocation/check.sh.
set -euo pipefail
out=$(realpath "${1:?allocation output directory required}")
cd "$(dirname "$0")/../.."
proof=allocation/boundary
cargo test --locked --manifest-path "$proof/audit-rust/Cargo.toml"
target=$(cargo metadata --locked --no-deps --format-version 1 | cargo run --quiet --locked --manifest-path "$proof/audit-rust/Cargo.toml" -- --metadata-target)
exe="$target/debug/examples/peer_campaign"
cargo build --locked --features obrain --example peer_campaign
"$exe" allocation-boundary "$out"
cargo run --quiet --locked --manifest-path "$proof/audit-rust/Cargo.toml" -- finite "$out/boundary.jsonl" > "$out/finite-summary.json"
cmp "$proof/finite-summary.json" "$out/finite-summary.json"
env -u THIS_HOLDOUT_DRIVERS "$exe" allocation-orders "$out"
options=()
if [[ -n "${THIS_HOLDOUT_DRIVERS:-}" ]]; then
    "$exe" allocation-witness "$out"
    options+=(--connected)
fi
cargo run --quiet --locked --manifest-path "$proof/audit-rust/Cargo.toml" -- orders "$out" allocation/runs.jsonl "${options[@]}" > "$out/orders-summary.json"
cmp "$proof/orders-summary.json" "$out/orders-summary.json"
