#!/usr/bin/env bash
# Builds tests/probe, examples and tests/acg for aarch64-unknown-linux-gnu, runs each under qemu-aarch64, and checks
# that stdout, stderr and the exit code are tests/expected's (the x86-64 build's, tests/run_examples.rs), or
# tests/expected/aarch64's where a program's output is the architecture's (a syscall number it names).
# (qemu's own report of a signal the program died of is not the program's stderr; a program that runs its own
# executable needs qemu registered with binfmt_misc, and is skipped without it)
# usage: tests/compare_aarch64.sh [file.rs ...]   (after cargo build --release; needs qemu-aarch64 and
#        aarch64-linux-gnu-gcc, or ZUSTC_CC_AARCH64. QEMU_LD_PREFIX defaults to /usr/aarch64-linux-gnu)
# ZFLAGS: more zustc flags (ZFLAGS=-O for optimized builds).
# Prints `ok`/`FAIL` per program and a summary; exits 1 if any failed.
set -u
self="$(cd "$(dirname "$0")" && pwd)/$(basename "$0")"
cd "$(dirname "$0")/.."
out=${OUT:-out/compare_aarch64}
mkdir -p "$out"
out=$(cd "$out" && pwd)
export QEMU_LD_PREFIX=${QEMU_LD_PREFIX:-/usr/aarch64-linux-gnu}
# (a run longer than this is a failure: some programs spin under emulation where they would not natively)
limit=${LIMIT:-60}

check() {
  local src=$1 d name exe exp code
  d=$(basename "$(dirname "$src")")
  name=$(basename "$src" .rs)
  exe="$out/$d.$name"
  exp="tests/expected/$d.$name"
  [ -f "$exp.code" ] || { echo "skip $d/$name (no expected output)"; return 0; }
  if grep -q 'current_exe()' "$src" && ! [ -e /proc/sys/fs/binfmt_misc/qemu-aarch64 ]; then
    echo "skip $d/$name (runs itself: needs qemu-aarch64 in binfmt_misc)"; return 0
  fi
  if ! ./target/release/zustc "$src" --target aarch64-unknown-linux-gnu --no-cache ${ZFLAGS:-} -o "$exe" >"$exe.log" 2>&1; then
    echo "FAIL $d/$name (zustc: $(head -1 "$exe.log"))"; return 1
  fi
  (cd tests/expected && timeout "$limit" qemu-aarch64 "$exe" </dev/null >"$exe.stdout" 2>"$exe.stderr.raw"); code=$?
  # (qemu's own lines, `qemu: uncaught target signal 6 (Aborted) - core dumped`, whose wording varies by version,
  # and newer coreutils timeout's `timeout: the monitored command dumped core`)
  grep -v -e '^qemu: ' -e '^timeout: the monitored command dumped core$' "$exe.stderr.raw" >"$exe.stderr"
  local want_out="$exp.stdout"
  [ -f "tests/expected/aarch64/$d.$name.stdout" ] && want_out="tests/expected/aarch64/$d.$name.stdout"
  if ! cmp -s "$exe.stdout" "$want_out"; then
    echo "FAIL $d/$name (stdout differs, exit $code vs $(cat "$exp.code"))"; return 1
  fi
  if ! cmp -s "$exe.stderr" "$exp.stderr"; then
    echo "FAIL $d/$name (stderr differs, exit $code vs $(cat "$exp.code")): $(diff "$exe.stderr.raw" "$exp.stderr" | head -5 | tr '\n' '|')"; return 1
  fi
  if [ "$code" != "$(tr -d '[:space:]' <"$exp.code")" ]; then
    echo "FAIL $d/$name (exit $code vs $(cat "$exp.code"))"; return 1
  fi
  echo "ok   $d/$name"
}

if [ "${1:-}" = "--one" ]; then
  check "$2"
  exit $?
fi

if [ $# -gt 0 ]; then
  files=("$@")
else
  files=(tests/probe/*.rs examples/*.rs tests/acg/*.rs)
fi
printf '%s\n' "${files[@]}" | OUT="$out" xargs -P "$(nproc)" -n 1 "$self" --one >"$out/results.txt"
sort -k2 "$out/results.txt" | grep -v '^ok' || true
pass=$(grep -c '^ok' "$out/results.txt")
skip=$(grep -c '^skip' "$out/results.txt")
fail=$(grep -c '^FAIL' "$out/results.txt")
echo "aarch64: $pass ok, $skip skipped, $fail failed"
# (a check that died before it printed its line is a failure the counts above miss)
if [ $((pass + skip + fail)) -ne ${#files[@]} ]; then
  echo "$(( ${#files[@]} - pass - skip - fail )) of ${#files[@]} checks printed no result"; exit 1
fi
[ "$fail" -eq 0 ]
