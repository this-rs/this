#!/usr/bin/env bash
# Extend the directory already verified by allocation/check.sh and boundary/check.sh.
set -euo pipefail
out=$(realpath "${1:?verified allocation output required}")
cd "$(dirname "$0")/../.."
proof=allocation/viability
cargo test --locked --manifest-path allocation/boundary/audit-rust/Cargo.toml
target=$(cargo metadata --locked --no-deps --format-version 1 | cargo run --quiet --locked --manifest-path allocation/boundary/audit-rust/Cargo.toml -- --metadata-target)
exe="$target/debug/examples/peer_campaign"
# Keep debug assertions and overflow checks. Optimize the two local
# crates for the exhaustive sweep, leaving the frozen witnesses unchanged.
cargo build --locked --features obrain --example peer_campaign \
  --config 'profile.dev.package.this-inert-generator.opt-level=2' \
  --config 'profile.dev.package.this-meta-rhizome.opt-level=2'
"$exe" allocation-protected "$out"
env -u THIS_HOLDOUT_DRIVERS "$exe" allocation-reserved "$out"
env -u THIS_HOLDOUT_DRIVERS cargo run --quiet --locked --manifest-path peer/interrupt-rust/Cargo.toml -- "$exe" "$out" allocation-reserved-
cargo run --quiet --locked --manifest-path allocation/boundary/audit-rust/Cargo.toml -- viability-finite "$out" > "$out/viability-finite.json"
cargo run --quiet --locked --manifest-path allocation/boundary/audit-rust/Cargo.toml -- viability-producers "$out" allocation > "$out/viability-producers.json"
cargo run --quiet --locked --manifest-path allocation/boundary/audit-rust/Cargo.toml -- viability-cross "$out"
cargo run --quiet --locked --manifest-path allocation/boundary/audit-rust/Cargo.toml -- viability-mutations "$out"
(cd "$out" && sha256sum --check "$OLDPWD/$proof/RECEIPTS")
if [[ -n "${THIS_HOLDOUT_DRIVERS:-}" ]]; then
    "$exe" allocation-reserved-live "$out"
    cargo run --quiet --locked --manifest-path allocation/boundary/audit-rust/Cargo.toml -- viability-producers "$out" allocation --live > "$out/viability-live.json"
    (cd "$out" && sha256sum --check "$OLDPWD/$proof/LIVE")
fi
