#!/usr/bin/env bash
# Reuse only the durable training panel created by allocation-fit or allocation/check.sh.
set -euo pipefail
out=$(realpath "${1:?allocation output directory required}")
cd "$(dirname "$0")/../.."
proof=allocation/boundary
python3 -B "$proof/test_verify.py"
target=$(cargo metadata --locked --no-deps --format-version 1 | python3 -c 'import json,sys; print(json.load(sys.stdin)["target_directory"])')
exe="$target/debug/examples/peer_campaign"
cargo build --locked --features obrain --example peer_campaign
"$exe" allocation-boundary "$out"
python3 -B "$proof/finite_verify.py" "$out/boundary.jsonl" > "$out/finite-summary.json"
cmp "$proof/finite-summary.json" "$out/finite-summary.json"
env -u THIS_HOLDOUT_DRIVERS "$exe" allocation-orders "$out"
options=()
if [[ -n "${THIS_HOLDOUT_DRIVERS:-}" ]]; then
    "$exe" allocation-witness "$out"
    options+=(--connected)
fi
python3 -B "$proof/orders.py" "$out" "${options[@]}" > "$out/orders-summary.json"
cmp "$proof/orders-summary.json" "$out/orders-summary.json"
