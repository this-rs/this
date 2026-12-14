#!/bin/sh
set -eu
cd "$(dirname "$0")"
umask 077
scratch=$(mktemp -d)
trap 'rm -rf "$scratch"' EXIT
cargo check --locked --no-default-features
test "$(cargo tree --locked --no-default-features --prefix none)" = 'smith-obrain-pilot v0.1.0 ('"$(pwd)"')'
cargo run --locked --quiet --features native-obrain -- "$scratch/store" > "$scratch/observation.json"
cmp expected.json "$scratch/observation.json"
cat "$scratch/observation.json"
