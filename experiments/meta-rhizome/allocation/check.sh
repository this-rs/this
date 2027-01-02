#!/usr/bin/env bash
# The connected option repeats the learned arm after all six sealed runs.
set -euo pipefail
out=$(realpath -m "${1:?new output directory required}")
cd "$(dirname "$0")/.."
(cd peer && sha256sum --check SHA256SUMS)
(cd allocation && sha256sum --check INPUTS ACQUISITIONS)
cargo test --locked --features obrain --example peer_campaign
cargo build --locked --features obrain --example peer_campaign
target=$(cargo metadata --locked --no-deps --format-version 1 | cargo run --quiet --locked --manifest-path allocation/boundary/audit-rust/Cargo.toml -- --metadata-target)
exe="$target/debug/examples/peer_campaign"
env -u THIS_PEER_DRIVERS "$exe" allocation-fit "$out"
cmp allocation/calibration.json "$out/calibration.json"
env -u THIS_HOLDOUT_DRIVERS "$exe" allocation-run "$out"
cargo run --quiet --locked --manifest-path peer/interrupt-rust/Cargo.toml -- "$exe" "$out" allocation-
for file in runs.jsonl summary.json recovery.json; do
    cmp "allocation/$file" "$out/$file"
done
if [[ -n "${THIS_HOLDOUT_DRIVERS:-}" ]]; then
    "$exe" allocation-connected "$out"
    grep '"arm":"learned"' "$out/runs.jsonl" | cmp - "$out/connected/runs.jsonl"
    for file in "$out"/logs/learned-*.json; do
        cmp "$file" "$out/connected/${file##*/}"
    done
fi
# Supplementary process test after a paid refusal and two peer-supported probes.
cargo run --quiet --locked --manifest-path peer/interrupt-rust/Cargo.toml -- "$exe" "$out" allocation-15-
cmp allocation/recovery-15.json "$out/recovery-15.json"
