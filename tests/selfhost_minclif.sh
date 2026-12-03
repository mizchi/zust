#!/usr/bin/env bash
# Compile zustc's native backend with itself and check the objects it emits.
set -euo pipefail
cd "$(dirname "$0")/.."

cargo build --release --bin zustc -q
zustc="${CARGO_TARGET_DIR:-target}/release/zustc"
mkdir -p out/selfhost
out=$(mktemp -d out/selfhost/minclif.XXXXXX)
trap 'status=$?; if [ "$status" -eq 0 ]; then rm -rf "$out"; else echo "Minclif self-host files: $out" >&2; fi' EXIT

python3 tests/selfhost/build_minclif.py > "$out/minclif.rs"
rustc --edition 2024 -O -Awarnings "$out/minclif.rs" -o "$out/rustc"
"$out/rustc" "$out/basic.rustc.o" "$out/ext.rustc.o" > "$out/ext.expected"

cat > "$out/basic.c" <<'C'
#include <stdio.h>
long mc_sum(long);
int mc_fib(int);
long mc_misc(long, long, long, long, long, long, long, long);
int main(void) {
    printf("%ld %d %ld\n", mc_sum(10), mc_fib(20), mc_misc(1,2,3,4,5,6,7,8));
    return 0;
}
C
cat > "$out/ext.c" <<'C'
long mc_ext(void);
int main(void) { return (int)mc_ext(); }
C
printf '45 6765 -1005\n' > "$out/basic.expected"

check_backend() {
  local build="$out/$1"
  shift
  mkdir "$build"
  "$zustc" --edition=2024 --backend="${SELFHOST_BACKEND:-minclif}" --no-cache "$@" "$out/minclif.rs" -o "$build/compiler"
  "$build/compiler" "$build/basic.o" "$build/ext.o" > "$build/ext.expected"
  cmp "$out/basic.rustc.o" "$build/basic.o"
  cmp "$out/ext.rustc.o" "$build/ext.o"
  diff -u "$out/ext.expected" "$build/ext.expected"

  cc "$out/basic.c" "$build/basic.o" -o "$build/basic"
  "$build/basic" > "$build/basic.stdout"
  diff -u "$out/basic.expected" "$build/basic.stdout"
  cc "$out/ext.c" "$build/ext.o" -o "$build/ext"
  "$build/ext" > "$build/ext.stdout"
  diff -u "$out/ext.expected" "$build/ext.stdout"
}

echo "Checking the minclif backend built by zustc"
check_backend debug
echo "Checking the minclif backend built by zustc with -O"
check_backend optimized -O
echo "ok: both builds of minclif emit and run the same objects as the rustc build"
