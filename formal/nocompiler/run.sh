#!/usr/bin/env bash
# Builds NoCompiler (pinned below) and zust-ncspike, compiles examples/*.rs with zustc to AArch64 and riscv64 beside
# the x86-64 build, and checks each function against its contract with NoCompiler's Rust checker (`safe check`,
# then `safe verify-text` against the object). Fails unless every verdict is the one examples/<name>.<target>.contracts
# expects.
#   NOCOMPILER=/path/to/nocompiler   use that binary instead of building the pinned one
# Needs git, cargo and python3; NoCompiler builds with stable Rust. (Lean proofs, `safe prove`, are not run here.)
set -eu
cd "$(dirname "$0")"
NOCOMPILER_REPO=https://github.com/h5i-dev/NoCompiler
NOCOMPILER_REV=cd025e22311c200b70c3416e646e6f8b2057b096
if [ -z "${NOCOMPILER:-}" ]; then
    if [ ! -d NoCompiler ]; then
        git clone --quiet "$NOCOMPILER_REPO" NoCompiler
    fi
    git -C NoCompiler checkout --quiet "$NOCOMPILER_REV"
    nocompiler_target=${CARGO_TARGET_DIR:-$PWD/NoCompiler/target}
    cargo build --locked --release --quiet --target-dir "$nocompiler_target" --manifest-path NoCompiler/Cargo.toml -p nocompiler-cli
    NOCOMPILER=$nocompiler_target/release/nocompiler
fi
mkdir -p out
# (zustc's crates are path dependencies here, so cargo shows their warnings: keep them in a log)
cargo build --locked --release --quiet --manifest-path spike/Cargo.toml 2> out/build.log || { cat out/build.log; exit 1; }
SPIKE=${CARGO_TARGET_DIR:-spike/target}/release/zust-ncspike
fail=0
for target in aarch64 riscv64; do
    for src in examples/*.rs; do
        name=$(basename "$src" .rs)
        OPT=1 "$SPIKE" "$target" "$src" "out/$target/$name" 2> "out/$target-$name.log" || { cat "out/$target-$name.log"; fail=1; continue; }
        python3 check.py "$NOCOMPILER" "$target" "out/$target/$name" "examples/$name.$target.contracts" || fail=1
    done
done
exit $fail
