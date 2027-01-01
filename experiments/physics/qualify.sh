#!/usr/bin/env bash
# From the This root, with two distinct clean checkouts and external receipts.
set -euo pipefail
head_revision=${1:?expected This commit}
solver=$(realpath "${2:?path to the pinned composition checkout}")
mkdir -p "${3:?output directory}"
out=$(realpath "$3")
pin=abc1e6123e13073578e88f75a854cb8c0f107dcb
check_tree() {
    test "$(git -C "$1" rev-parse HEAD)" = "$2"
    test -z "$(git -C "$1" status --porcelain --untracked-files=all)"
    git -C "$1" rev-parse HEAD 'HEAD^{tree}'
}
check_tree . "$head_revision" > "$out/host.txt"
check_tree "$solver" "$pin" > "$out/solver.txt"
test "$(tail -1 "$out/solver.txt")" = db983af0b995af6d7a9829eacc1b72e4167239bb
rustc -Vv > "$out/compiler.txt"
cargo -V >> "$out/compiler.txt"
(
    cd experiments/physics
    grep -Fq "rev=$pin#$pin" Cargo.lock
    cp Cargo.lock "$out/physics.lock"
    sha256sum Cargo.toml Cargo.lock src/*.rs examples/*.rs tests/*.rs tests/support/*.rs TRANSFER.md qualify.sh > "$out/inputs.sha256"
    cargo fmt --check
    cargo clippy --locked --all-targets -- -D warnings
    sha256sum lattice/Cargo.toml lattice/tests/*.rs >> "$out/inputs.sha256"
    # Isolate the client feature graph. Seed from the host lock, add only
    # the pinned lattice and JSON crates, then freeze and archive the result.
    cargo tree --locked -p this-physics > "$out/host-deps.txt"
    (
        cd lattice
        if [[ ! -f Cargo.lock ]]; then cp ../Cargo.lock Cargo.lock; fi
        cargo fetch
        rev=bb7fbc4f8fa1ca56383dd49f5d09d6e334a69ad8
        test "$(grep -Fc "rev=$rev#$rev" Cargo.lock)" -eq 2
        cargo tree --locked -p this-physics | cmp - "$out/host-deps.txt"
        cp Cargo.lock "$out/lattice.lock"
        cargo fmt --check
        cargo clippy --locked --tests -- -D warnings
        cargo test --locked --test exchange |& tee "$out/lattice.log"
        grep -Fq 'test result: ok. 1 passed' "$out/lattice.log"
    )
    path_receipt() {
        cargo test --release --locked --test path metrics -- --exact --nocapture --test-threads=1 |
            sed -nE 's/^test metrics \.\.\. //; /^path=/p'
    }
    path_receipt > "$out/path.txt"
    test "$(grep -c '^path=' "$out/path.txt")" -eq 4
    path_receipt | cmp - "$out/path.txt"
    cargo test --locked |& tee "$out/debug.log"
    cargo test --release --locked |& tee "$out/release.log"
    cargo run --release --locked --example witness > "$out/witness.txt"
    cargo run --release --locked --example witness | cmp - "$out/witness.txt"
    # Exclude the harness clock and test headings from the deterministic record.
    transfer_receipt() {
        cargo test --release --locked --test transfer metrics -- --exact --nocapture --test-threads=1 |
            sed -nE 's/^test metrics \.\.\. //; /^(case|zone|L1_W|oracle_out_J)=/p'
    }
    transfer_receipt > "$out/transfer.txt"
    test "$(grep -c '^case=' "$out/transfer.txt")" -eq 10
    transfer_receipt | cmp - "$out/transfer.txt"
) |& tee "$out/physics.log"

# The parent workspaces ignore their locks. Preserve both resolved graphs.
regression() {
    local label=$1
    shift
    if [[ ! -f Cargo.lock ]]; then cargo generate-lockfile; fi
    cp Cargo.lock "$out/$label.lock"
    cargo test --locked -p this-inert-generator "$@" |& tee "$out/$label.log"
}
regression native --lib --test descent --test guarded_repairs &
native_pid=$!
(
    cd "$solver"
    regression composition --features composition --test composition --test composition_oracle
) &
composition_pid=$!
status=0
wait "$native_pid" || status=1
wait "$composition_pid" || status=1
test "$status" = 0
check_tree . "$head_revision" | cmp - "$out/host.txt"
check_tree "$solver" "$pin" | cmp - "$out/solver.txt"
(cd "$out" && sha256sum *.txt *.lock *.log inputs.sha256 > checksums.sha256)
