#!/usr/bin/env bash
# Compare the entire syntax crate against rustc in one bundle (issue #1604).
set -euo pipefail
cd "$(dirname "$0")/.."
cargo build --locked --release --bin zustc
seed="${CARGO_TARGET_DIR:-target}/release/zustc"
mkdir -p out/selfhost
out=$(mktemp -d out/selfhost/syntax.XXXXXX)
trap 'status=$?; if [ "$status" -eq 0 ]; then rm -rf "$out"; else echo "Syntax files: $out" >&2; fi' EXIT
src="$out/syntax.rs"
python3 tests/selfhost/build_syntax.py "$out" > "$src"
rustc --edition=2024 -Awarnings "$src" -o "$out/reference"
export LC_ALL=C
inputs=(tests/probe/*.rs examples/*.rs crates/*/src/*.rs)
"$out/reference" "${inputs[@]}" > "$out/expected"
test "$(grep -c '^file ' "$out/expected")" -eq "${#inputs[@]}"
"$seed" check --edition=2024 --no-cache -j 4 "$src"
for opt in debug release; do
    flags=()
    if [ "$opt" = release ]; then flags+=(-O); fi
    "$seed" --edition=2024 --no-cache -j 4 "${flags[@]}" "$src" -o "$out/$opt"
    "$out/$opt" "${inputs[@]}" > "$out/$opt.out"
    diff -u "$out/expected" "$out/$opt.out"
    echo "ok syntax $opt (${#inputs[@]} inputs)"
done
