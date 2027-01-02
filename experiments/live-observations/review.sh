#!/usr/bin/env bash
# No network or sibling engine is needed if the locked dependencies are cached.
set -euo pipefail
mkdir "${1:?new output directory required}"
out=$(cd "$1" && pwd)
cd "$(dirname "$0")"
(
    if [[ -n ${THIS_TARGET_DIR:-} ]]; then export CARGO_TARGET_DIR="$THIS_TARGET_DIR"; fi
    cargo run --locked --example paired -- "$out/primary" > "$out/paired-results.jsonl"
    cargo run --locked --example paired -- "$out/corrected" captures/paired-corrected.jsonl > "$out/paired-corrected-results.jsonl"
    cargo run --locked --example revision -- "$out/revised" > "$out/revision-result.json"
    cargo run --locked --example clarification > "$out/clarification-result.json"
)
for f in paired-results.jsonl paired-corrected-results.jsonl revision-result.json clarification-result.json; do
    cmp "$f" "$out/$f"
done
sha256sum captures/paired*.jsonl paired-inputs.jsonl paired-producer/Cargo.lock \
    PAIRED_PROTOCOL.md REVISION_PROTOCOL.md clarification.json > "$out/fixtures"
for view in primary/{monitor,withdrawn,conflict-2,conflict-4} corrected/{monitor,withdrawn} revised/{revision,retired}; do
    cargo run --locked --manifest-path ../meta-rhizome/Cargo.toml --features obrain --example reopen_measurements \
        < "$out/$view.json" > "$out/$view-archive.jsonl"
    cat "$out/$view-archive.jsonl" >> "$out/history.jsonl"
done
cmp review-history.jsonl "$out/history.jsonl"
