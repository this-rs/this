#!/usr/bin/env bash
# Linux. Only the child started by interrupt.py is killed.
set -euo pipefail
out=$(realpath -m "${1:?new output directory required}")
cd "$(dirname "$0")/.."
(cd peer && sha256sum --check SHA256SUMS)
cargo test --locked --features obrain --example peer_campaign
cargo build --locked --features obrain --example peer_campaign
target=$(cargo metadata --locked --no-deps --format-version 1 | python3 -c 'import json,sys; print(json.load(sys.stdin)["target_directory"])')
exe="$target/debug/examples/peer_campaign"
"$exe" run "$out"
python3 peer/interrupt.py "$exe" "$out"
# Exploratory controls deliberately use only the archived measurements.
env -u THIS_PEER_DRIVERS "$exe" ablation "$out"
for file in runs.jsonl summary.json recovery.json ablation.json ablation.jsonl; do
    cmp "peer/$file" "$out/$file"
done
