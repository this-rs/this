#!/usr/bin/env bash
# Build the pinned native producers in three separate workspaces.
set -euo pipefail
out=$(realpath -m "${1:?new driver directory required}")
three=$(realpath "${2:?This-3D checkout required}")
game=$(realpath "${3:?Game checkout required}")
here=$(cd "$(dirname "$0")" && pwd)
audit="$here/../allocation/boundary/audit-rust/Cargo.toml"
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
        if [[ $name == brain && -n ${BRAIN_TARGET_DIR:-} ]]; then
            export CARGO_TARGET_DIR="$BRAIN_TARGET_DIR" CARGO_PROFILE_DEV_DEBUG=0
        fi
        cargo build --locked --example capacity "$@"
        target=$(cargo metadata --locked --no-deps --format-version 1 | cargo run --quiet --locked --manifest-path "$audit" -- --metadata-target)
        cp "$target/debug/examples/capacity" "$out/$name"
        git rev-parse HEAD > "$out/$name.rev"
    )
}
case "${4:-peer}" in
    peer)
        file=cases.json
        pin "$three" 31f6b419baa7868fdc38d04611f6db83c1c9ae54
        pin "$game" e702388f2527a89c97e24fdc647cc6183ec76a46
        ;;
    allocation)
        file=holdout.json
        here="$here/../allocation"
        pin "$three" ec7d95a553cb63443f8eacbb1298f729e967b617
        pin "$game" aa72c547267b0db08bb020d772bbfcb115eba517
        ;;
    *) exit 2 ;;
esac
cmp "$three/crates/monitor/examples/capacity/$file" "$here/cases/3d.json"
cmp "$game/crates/partie/examples/capacity/$file" "$here/cases/game.json"
build 3d "$three" -p this-3d-monitor
build game "$game" -p this-game-partie --features monitor
build brain "$here/../../live-observations"
if [[ "$file" == holdout.json ]]; then
    for domain in 3d game brain; do
        "$out/$domain" --holdout > "$out/$domain.jsonl"
    done
else
    "$out/brain" > "$out/brain.jsonl"
    for domain in 3d game; do
        for i in {0..17}; do
            for p in {0..5}; do "$out/$domain" "$i" "$p"; done
        done > "$out/$domain.jsonl"
    done
fi
for domain in 3d game brain; do
    cmp "$out/$domain.jsonl" "$here/packets/$domain.jsonl"
done
