#!/usr/bin/env bash
# Standalone replay. Use a new directory so prior outputs cannot satisfy a check.
set -euo pipefail
out=$(realpath -m "${1:?new output directory required}")
cd "$(dirname "$0")/../.."
proof=allocation/fresh
cargo test --locked --manifest-path "$proof/audit-rust/Cargo.toml"
cargo test --locked --manifest-path allocation/boundary/audit-rust/Cargo.toml
(cd "$proof" && sha256sum --check INPUTS)
(cd peer && sha256sum --check SHA256SUMS)
(cd allocation && sha256sum --check INPUTS ACQUISITIONS)
cargo build --locked --features obrain --example peer_campaign \
  --config 'profile.dev.package.this-inert-generator.opt-level=2' \
  --config 'profile.dev.package.this-meta-rhizome.opt-level=2'
target=$(cargo metadata --locked --no-deps --format-version 1 | cargo run --quiet --locked --manifest-path allocation/boundary/audit-rust/Cargo.toml -- --metadata-target)
exe="$target/debug/examples/peer_campaign"
env -u THIS_PEER_DRIVERS "$exe" allocation-fit "$out"
cmp allocation/calibration.json "$out/calibration.json"
for group in fresh dual; do
    "$exe" "allocation-$group-finite" "$out"
    env -u THIS_FRESH_DRIVERS "$exe" "allocation-$group" "$out"
    env -u THIS_FRESH_DRIVERS cargo run --quiet --locked --manifest-path peer/interrupt-rust/Cargo.toml -- "$exe" "$out" "allocation-$group-"
done
env -u THIS_FRESH_DRIVERS "$exe" allocation-dual-scale "$out"
cargo run --quiet --locked --manifest-path allocation/boundary/audit-rust/Cargo.toml -- fresh-finite "$out" > "$out/finite.json"
cargo run --quiet --locked --manifest-path allocation/boundary/audit-rust/Cargo.toml -- fresh-finite "$out" --dual > "$out/dual-finite.json"
cargo run --quiet --locked --manifest-path "$proof/audit-rust/Cargo.toml" -- "$out" "$proof" --full > "$out/verify.json"
cargo run --quiet --locked --manifest-path "$proof/audit-rust/Cargo.toml" -- "$out" "$proof" --dual > "$out/dual.json"
cargo run --quiet --locked --manifest-path "$proof/audit-rust/Cargo.toml" -- "$out" "$proof" --scale > "$out/scale.json"
(cd "$out" && sha256sum --check "$OLDPWD/$proof/RECEIPTS")
if [[ -n "${THIS_FRESH_DRIVERS:-}" ]]; then
    "$exe" allocation-fresh-live "$out"
    "$exe" allocation-dual-live "$out"
    cargo run --quiet --locked --manifest-path "$proof/audit-rust/Cargo.toml" -- "$out" "$proof" --live > "$out/verify-live.json"
    cargo run --quiet --locked --manifest-path "$proof/audit-rust/Cargo.toml" -- "$out" "$proof" --dual --live > "$out/dual-live.json"
    (cd "$out" && sha256sum --check "$OLDPWD/$proof/LIVE")
fi
