#!/usr/bin/env bash
# Four trusted checkouts, one empty destination. Does not clone or switch branches.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$here/../../.." && pwd)
mkdir "${1:?new output directory required}"
out=$(cd "$1" && pwd)
mkdir "$out/frames"
pin() {
    local repo="$1" expected="$2"
    test "$(git -C "$root/$repo" rev-parse HEAD)" = "$expected"
    test -z "$(git -C "$root/$repo" status --porcelain --untracked-files=all)"
    printf '%s %s\n' "$repo" "$expected" >> "$out/revisions.txt"
}
pin this-3d 5277b5902b1c7121adec0b06c2505c63a7b9674e
pin this-game 5f849e0816418982a786259fdd98470feefb3a72
pin atelier 57354d7c3da5e9a48f3ca9e0936b92d5fe57bc01
pin this "$(git -C "$here" rev-parse HEAD)"
rustc -Vv >> "$out/revisions.txt"
three_d() { (cd "$root/this-3d" && cargo run --locked -q -p this-3d-monitor --example porous_capture -- "$@"); }
game() { (cd "$root/this-game" && cargo run --locked -q -p this-game-partie --features monitor --example monitor -- "$@"); }
three_d > "$out/frames/3d.jsonl"
game --export > "$out/frames/game.jsonl"
echo "0077d0247fe2e6fab63fb448d0c877d8321c26c7e5ec708eb042437ddbc6036a  $root/this-game/runtime/test/fixtures/corps/sauvetage.json" | sha256sum --check
game --rescue > "$out/frames/rescue.jsonl"
cd "$here"
CARGO_PROFILE_DEV_DEBUG=0 CARGO_TARGET_DIR="${THIS_TARGET_DIR:-$here/target}" cargo run --locked -q -- "$out/views" "$out/frames" > "$out/results.jsonl"
cmp results.jsonl "$out/results.jsonl"
cmp rescue-result.json "$out/views/rescue-result.json"
for view in monitor fixed withdrawn rescue; do
    three_d --inspect < "$out/views/$view.json" > "$out/$view-3d.json"
    game --inspect < "$out/views/$view.json" > "$out/$view-game.json"
    CARGO_PROFILE_DEV_DEBUG=0 cargo run -q --locked --manifest-path ../meta-rhizome/Cargo.toml --features obrain --example reopen_measurements \
        < "$out/views/$view.json" > "$out/$view-archive.jsonl"
done
atelier="$root/atelier/experiments/atelier-monitor"
cargo build --locked -q --manifest-path "$atelier/Cargo.toml"
driver=$(cargo metadata --manifest-path "$atelier/Cargo.toml" --locked --format-version 1 --no-deps | cargo run --quiet --locked --manifest-path verify-views-rust/Cargo.toml -- --metadata-driver)
cargo run --quiet --locked --manifest-path verify-views-rust/Cargo.toml -- "$out" "$driver" | tee "$out/verification.txt"
CARGO_PROFILE_DEV_DEBUG=0 bash review.sh "$out/composed"
for view in primary/{monitor,withdrawn,conflict-2,conflict-4} corrected/{monitor,withdrawn} revised/{revision,retired}; do
    three_d --inspect < "$out/composed/$view.json" > "$out/composed/$view-3d.json"
    game --inspect < "$out/composed/$view.json" > "$out/composed/$view-game.json"
done
cargo run --quiet --locked --manifest-path verify-views-rust/Cargo.toml -- "$out/composed" "$driver" --composed | tee "$out/composed/verification.txt"
