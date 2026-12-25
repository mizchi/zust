#!/usr/bin/env bash
# Build zustc with itself twice, compare the emitted objects, and run a
# program compiled by both generations. The full test also compares against
# the rustc-built bundle and bootstraps through Cranelift.
set -euo pipefail
cd "$(dirname "$0")/.."

case "${1:-}" in
  ""|--bootstrap-only) ;;
  *) echo "usage: $0 [--bootstrap-only]" >&2; exit 2 ;;
esac
bootstrap_only=${1:-}

cargo build --release --bin zustc -q
seed="${CARGO_TARGET_DIR:-target}/release/zustc"
jobs=${SELFHOST_JOBS:-2}
mkdir -p out/selfhost
out=$(mktemp -d out/selfhost/compiler.XXXXXX)
trap 'status=$?; if [ "$status" -eq 0 ]; then rm -rf "$out"; else echo "Self-host files: $out" >&2; fi' EXIT
src="$out/compiler_main.rs"
rustc --edition=2024 --test -A dead_code tests/selfhost/standins.rs -o "$out/standins"
"$out/standins"
python3 tests/selfhost/build_compiler.py "$out" > "$src"

echo "Building stage 1 with the Cargo-built zustc (minclif)"
"$seed" --edition=2024 --backend=minclif --no-cache --keep-obj -j "$jobs" -O "$src" -o "$out/stage1"

echo "Building stage 2 with stage 1"
"$out/stage1" --edition=2024 --no-cache --keep-obj -j "$jobs" -O "$src" -o "$out/stage2"
if ! cmp "$out/stage1.o" "$out/stage2.o"; then
  echo "FAIL: stage 2 did not reproduce the stage 1 object" >&2
  exit 1
fi

printf 'fn main() { println!("self-host {}", 6 * 7); }\n' > "$out/probe.rs"
printf 'self-host 42\n' > "$out/probe.expected"
for stage in stage1 stage2; do
  "$out/$stage" --edition=2024 --no-cache -j "$jobs" -O "$out/probe.rs" -o "$out/$stage-probe"
  "$out/$stage-probe" > "$out/$stage-probe.stdout"
  diff -u "$out/probe.expected" "$out/$stage-probe.stdout"
done
echo "ok: stage 1 and stage 2 reproduce the same object and compile a runnable program"

if [ "$bootstrap_only" = --bootstrap-only ]; then
  exit 0
fi

rustc --edition 2024 -O -Awarnings "$src" -o "$out/reference"
mkdir -p "$out/cc/r" "$out/cc/c"
same=0; diff_o=0; diff_run=0; fail=0
for f in tests/probe/*.rs examples/*.rs tests/acg/*.rs; do
  n=$(basename "$f" .rs)
  a="$out/cc/r/$n"; b="$out/cc/c/$n"
  ra=0; rb=0
  "$out/reference" --no-cache --keep-obj "$f" -o "$a" 2> "$a.err" || ra=$?
  "$out/stage1" --no-cache --keep-obj "$f" -o "$b" 2> "$b.err" || rb=$?
  if [ "$ra" -ne 0 ] || [ "$rb" -ne 0 ]; then
    if [ "$ra" -ne "$rb" ] || ! cmp -s "$a.err" "$b.err"; then
      echo "DIFF $n: build status or diagnostics differ"; fail=1
    fi
    continue
  fi
  if ! cmp -s "$a.o" "$b.o"; then
    echo "DIFF $n: .o differs"; diff_o=$((diff_o + 1)); fail=1
    continue
  fi
  "$a" < /dev/null > "$a.stdout" 2> /dev/null || ra=$?
  "$b" < /dev/null > "$b.stdout" 2> /dev/null || rb=$?
  if [ "$ra" -ne "$rb" ] || ! cmp -s "$a.stdout" "$b.stdout"; then
    echo "DIFF $n: output differs"; diff_run=$((diff_run + 1)); fail=1
    continue
  fi
  same=$((same + 1))
done
echo "compiled by both compilers: $same same, $diff_o .o differ, $diff_run outputs differ"

echo "Bootstrapping through Cranelift"
"$seed" --edition=2024 --backend=cranelift --no-cache -j "$jobs" -O "$src" -o "$out/cranelift"
"$out/cranelift" --edition=2024 --no-cache --keep-obj -j "$jobs" -O "$src" -o "$out/cranelift-stage2"
if ! cmp "$out/stage2.o" "$out/cranelift-stage2.o"; then
  echo "FAIL: the Cranelift-built compiler emitted a different object" >&2
  exit 1
fi
exit "$fail"
