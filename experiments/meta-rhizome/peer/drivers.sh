#!/usr/bin/env bash
# Build the pinned native producers in three separate workspaces.
set -euo pipefail
out=$(realpath -m "${1:?new driver directory required}")
three=$(realpath "${2:?This-3D checkout required}")
game=$(realpath "${3:?Game checkout required}")
here=$(cd "$(dirname "$0")" && pwd)
mkdir "$out"
pin(){
    test "$(git -C "$1" rev-parse HEAD)" = "$2"
    test -z "$(git -C "$1" status --porcelain --untracked-files=all)"
}
build(){
    local name="$1" repo="$2" target
    shift 2
    (
        cd "$repo"
        cargo build --locked --example capacity "$@"
        target=$(cargo metadata --locked --no-deps --format-version 1 | python3 -c 'import json,sys; print(json.load(sys.stdin)["target_directory"])')
        cp "$target/debug/examples/capacity" "$out/$name"
        git rev-parse HEAD > "$out/$name.rev"
    )
}
pin "$three" 31f6b419baa7868fdc38d04611f6db83c1c9ae54
pin "$game" e702388f2527a89c97e24fdc647cc6183ec76a46
cmp "$three/crates/monitor/examples/capacity/cases.json" "$here/cases/3d.json"
cmp "$game/crates/partie/examples/capacity/cases.json" "$here/cases/game.json"
build 3d "$three" -p this-3d-monitor
build game "$game" -p this-game-partie --features monitor
build brain "$here/../../live-observations"
"$out/brain" > "$out/brain.jsonl"
for domain in 3d game; do
    for i in {0..17}; do
        for p in {0..5}; do "$out/$domain" "$i" "$p"; done
    done > "$out/$domain.jsonl"
done
for domain in 3d game brain; do
    cmp "$out/$domain.jsonl" "$here/packets/$domain.jsonl"
done
