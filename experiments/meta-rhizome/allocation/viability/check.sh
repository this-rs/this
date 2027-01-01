#!/usr/bin/env bash
# Extend the directory already verified by allocation/check.sh and boundary/check.sh.
set -euo pipefail
out=$(realpath "${1:?verified allocation output required}")
cd "$(dirname "$0")/../.."
proof=allocation/viability
target=$(cargo metadata --locked --no-deps --format-version 1 | python3 -c 'import json,sys; print(json.load(sys.stdin)["target_directory"])')
exe="$target/debug/examples/peer_campaign"
# Keep debug assertions and overflow checks. Optimize the two local
# crates for the exhaustive sweep, leaving the frozen witnesses unchanged.
cargo build --locked --features obrain --example peer_campaign \
  --config 'profile.dev.package.this-inert-generator.opt-level=2' \
  --config 'profile.dev.package.this-meta-rhizome.opt-level=2'
"$exe" allocation-protected "$out"
env -u THIS_HOLDOUT_DRIVERS "$exe" allocation-reserved "$out"
env -u THIS_HOLDOUT_DRIVERS python3 peer/interrupt.py "$exe" "$out" allocation-reserved-
python3 -B "$proof/finite_verify.py" "$out" > "$out/viability-finite.json"
python3 -B "$proof/producer_verify.py" "$out" > "$out/viability-producers.json"
python3 -B "$proof/cross_check.py" "$out"
python3 -B "$proof/test_verify.py" "$out"
(cd "$out" && sha256sum --check "$OLDPWD/$proof/RECEIPTS")
if [[ -n "${THIS_HOLDOUT_DRIVERS:-}" ]]; then
    "$exe" allocation-reserved-live "$out"
    python3 -B "$proof/producer_verify.py" "$out" --live > "$out/viability-live.json"
    (cd "$out" && sha256sum --check "$OLDPWD/$proof/LIVE")
fi
