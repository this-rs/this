#!/usr/bin/env bash
# Standalone replay. Use a new directory so prior outputs cannot satisfy a check.
set -euo pipefail
out=$(realpath -m "${1:?new output directory required}")
cd "$(dirname "$0")/../.."
proof=allocation/fresh
(cd "$proof" && sha256sum --check INPUTS)
(cd peer && sha256sum --check SHA256SUMS)
(cd allocation && sha256sum --check INPUTS ACQUISITIONS)
cargo build --locked --features obrain --example peer_campaign \
  --config 'profile.dev.package.this-inert-generator.opt-level=2' \
  --config 'profile.dev.package.this-meta-rhizome.opt-level=2'
target=$(cargo metadata --locked --no-deps --format-version 1 | python3 -c 'import json,sys; print(json.load(sys.stdin)["target_directory"])')
exe="$target/debug/examples/peer_campaign"
env -u THIS_PEER_DRIVERS "$exe" allocation-fit "$out"
cmp allocation/calibration.json "$out/calibration.json"
for group in fresh dual; do
    "$exe" "allocation-$group-finite" "$out"
    env -u THIS_FRESH_DRIVERS "$exe" "allocation-$group" "$out"
    env -u THIS_FRESH_DRIVERS python3 peer/interrupt.py "$exe" "$out" "allocation-$group-"
done
env -u THIS_FRESH_DRIVERS "$exe" allocation-dual-scale "$out"
python3 -B "$proof/test_verify.py"
python3 -B "$proof/finite.py" "$out" > "$out/finite.json"
python3 -B "$proof/finite.py" "$out" --dual > "$out/dual-finite.json"
python3 -B "$proof/verify.py" "$out" > "$out/verify.json"
python3 -B "$proof/dual.py" "$out" > "$out/dual.json"
python3 -B "$proof/scale.py" "$out" > "$out/scale.json"
(cd "$out" && sha256sum --check "$OLDPWD/$proof/RECEIPTS")
if [[ -n "${THIS_FRESH_DRIVERS:-}" ]]; then
    "$exe" allocation-fresh-live "$out"
    "$exe" allocation-dual-live "$out"
    python3 -B "$proof/verify.py" "$out" --live > "$out/verify-live.json"
    python3 -B "$proof/dual.py" "$out" --live > "$out/dual-live.json"
    (cd "$out" && sha256sum --check "$OLDPWD/$proof/LIVE")
fi
