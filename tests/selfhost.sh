#!/usr/bin/env bash
# Self-host check: compiles parts of zustc's own source that depend on no external crate with zustc, and checks that
# the build gives the same output for the same input as the build compiled with rustc.
#   link:    crates/codegen/src/link.rs (finds a linker and runs it directly) and crates/core/src/testgen.rs → links C .o
#            files and runs them (std::path / process::Command)
#   minclif: tests/selfhost_minclif.sh (the minimal backend in place of Cranelift) → whether the ELF .o with assembled
#            fns is the same bytes as the rustc version's; the .o the zustc version writes is linked with a C main and run
#   enc:     crates/syntax/src/enc.rs (cache serialization; macros, static trait calls) and crates/base/src/fxhash.rs
#            (FxHasher / FxMap)
# The steps that compiled slices of the syntax crate (lexer, prelude, macros, parse, ast_*, program) were removed: its
# modules now depend on one another, and the whole crate is to be self-hosted as one step (#1604).
# CI runs this script (.github/workflows/selfhost.yml).
set -uo pipefail
cd "$(dirname "$0")/.."
# The backend on the zustc side is SELFHOST_BACKEND (default minclif: the path that uses no external crates; cranelift also works)
cargo build --release -q --bin zustc || exit 1
zustc_cmd() { "${CARGO_TARGET_DIR:-target}/release/zustc" --backend="${SELFHOST_BACKEND:-minclif}" "$@"; }
out=out/selfhost
mkdir -p "$out"
fail=0
python3 tests/selfhost/build_link.py > "$out/link_main.rs"
printf '#include <stdio.h>\nint main(void){puts("hello from obj");return 0;}\n' > "$out/hello.c"
cc -c "$out/hello.c" -o "$out/hello.o" || exit 1
rustc --edition 2024 -O -Awarnings "$out/link_main.rs" -o "$out/link_rustc" || exit 1
rm -f "$out/hello_x" "$out/hello_x.link"
"$out/link_rustc" "$out/hello.o" "$out/hello_x" > "$out/link.rustc.out"
for opt in "" -O; do
  if ! zustc_cmd "$out/link_main.rs" -o "$out/link_zustc" $opt; then
    echo "FAIL link $opt (zustc)"; fail=1; continue
  fi
  rm -f "$out/hello_x" "$out/hello_x.link"
  "$out/link_zustc" "$out/hello.o" "$out/hello_x" > "$out/link.zustc.out"
  if cmp -s "$out/link.rustc.out" "$out/link.zustc.out"; then
    echo "ok   link $opt ($(wc -l < "$out/link.rustc.out") lines)"
  else
    echo "DIFF link $opt"; diff "$out/link.rustc.out" "$out/link.zustc.out" | head; fail=1
  fi
done
"tests/selfhost_minclif.sh" || fail=1
python3 tests/selfhost/build_enc.py > "$out/enc_main.rs"
rustc --edition 2024 -O -Awarnings "$out/enc_main.rs" -o "$out/enc_rustc" || exit 1
for opt in "" -O; do
  if ! zustc_cmd "$out/enc_main.rs" -o "$out/enc_zustc" $opt; then
    echo "FAIL enc $opt (zustc)"; fail=1; continue
  fi
  if cmp -s <("$out/enc_rustc") <("$out/enc_zustc"); then
    echo "ok   enc $opt ($("$out/enc_rustc" | wc -l) lines)"
  else
    echo "DIFF enc $opt"; diff <("$out/enc_rustc") <("$out/enc_zustc") | head; fail=1
  fi
done
exit $fail
