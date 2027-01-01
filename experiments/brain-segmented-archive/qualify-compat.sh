#!/usr/bin/env bash
# From the repository root, after building the current lab-archive-worker
# into $1/lab-archive-worker.wasm. Optional $2 is the pinned Git checkout.
set -euo pipefail
out=$(cd "$1" && pwd)
history=${2:-.}
test -s "$out/lab-archive-worker.wasm"
work=$(mktemp -d "${RUNNER_TEMP:-${TMPDIR:-/tmp}}/brain-compat.XXXXXXXX")
echo "Isolated builds in $work"
for number in 723 725; do
    case "$number" in
      723) rev=51464b82eb51db9082f04cc04f0d801be1652cbb ;;
      725) rev=411a06b802ecdb8c9c8202a4b9e8e4141d9a6c31 ;;
    esac
    git -C "$history" rev-parse --verify "$rev^{commit}" | grep -Fx "$rev"
    git -C "$history" rev-parse "$rev" "$rev^{tree}" > "$out/$number.source"
    dir="$work/$number"
    mkdir "$dir"
    git -C "$history" archive "$rev" | tar -xf - -C "$dir"
    # Cargo.lock is ignored. Resolve the old workspace membership from the
    # candidate lock, then preserve the exact lock used by each reader.
    cp Cargo.lock "$dir/"
    (
        cd "$dir"
        export CARGO_TARGET_DIR="$dir/target"
        args=(-p this-brain --target wasm32-unknown-unknown --no-default-features --features lab-archive-worker)
        cargo tree "${args[@]}" > "$out/$number.tree"
        cargo build --locked --release "${args[@]}"
        cp Cargo.lock "$out/$number.lock"
        cp target/wasm32-unknown-unknown/release/this_brain.wasm "$out/$number.wasm"
    )
done
node experiments/brain-segmented-archive/compatibility.test.mjs \
    "$out/723.wasm" "$out/725.wasm" "$out/lab-archive-worker.wasm" | tee "$out/compatibility.jsonl"
