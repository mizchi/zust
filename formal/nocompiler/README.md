# formal/nocompiler/

zustc's AArch64 and RV64 code checked for memory safety by [NoCompiler](https://github.com/h5i-dev/NoCompiler), a
typed assembly checker whose soundness is proved in Lean 4 against AArch64 and RV64 machine semantics. It trusts neither the
compiler nor whoever writes the annotations, so it can check a compiler like zustc whose own checks are partial.
Background and results: [docs/reports/2026-12-04-01-nocompiler-spike.md](../../docs/reports/2026-12-04-01-nocompiler-spike.md)
(RV64) and [docs/reports/2026-12-04-02-nocompiler-aarch64.md](../../docs/reports/2026-12-04-02-nocompiler-aarch64.md)
(AArch64).

This is a spike: nothing here is part of the zust workspace or of the zustc build, and the contracts are written by
hand.

```bash
formal/nocompiler/run.sh
```

It clones NoCompiler at a pinned commit into `NoCompiler/` (or uses `NOCOMPILER=/path/to/nocompiler`), builds it
and `zust-ncspike`, compiles each example for AArch64 and riscv64, and prints one line per function and target
with its verdict. It fails unless every verdict is the expected one.

| path | what |
|---|---|
| `spike/` | `zust-ncspike <aarch64\|riscv64> <src.rs> <outdir>`: builds the program with zustc as usual, and also compiles each function's minclif recording with Cranelift for the target into `<outdir>/<target>.o`. `build.rs` copies zustc's Cranelift backend (`crates/clif`) and retargets it; the build fails if an edit no longer applies |
| `check.py` | for each expected verdict: `nocompiler safe skeleton` (the function as text tied to the object's bytes), the contract added as `#:` lines, `safe check`, and `safe verify-text` for a checked function |
| `examples/slices.rs` | `sum` and `read_at` (memory safe), `get_nocheck` and `get_off_by_one` (out-of-bounds reads in `unsafe`), over `&[T]` |
| `examples/raw.rs` | `sum_raw` (memory safe) and `sum_raw_oob` (reads one past the end), over a raw pointer and a length |
| `examples/<name>.<target>.contracts` | their contracts, loop invariants and expected verdicts, per target (the registers and labels differ) |

## Verdicts

| function | riscv64 | aarch64 |
|---|---|---|
| `sum`, `read_at` | checked | rejected (`profile`, see below) |
| `get_nocheck`, `get_off_by_one` | rejected (`mem-bounds`) | rejected (`mem-bounds`) |
| `sum_raw` | checked | checked |
| `sum_raw_oob` | rejected (`mem-bounds`) | rejected (`mem-bounds`) |

On AArch64, NoCompiler (as of the pinned commit) has no stores while a capability has fields. zustc passes `&[T]` as
the address of its (pointer, length) pair, so a slice's contract has fields, and a function that saves x29/x30 (any
that calls, here zustc's panic report) has a store. So memory-safe slice functions that call are rejected there.

## What the spike changes in Cranelift's code

NoCompiler reads RV64IM + Zba + Zbb with no compressed instructions (and its AArch64 profile), and the relocations
a compiler writes for a call or a PC-relative address. Cranelift's output needs these changes:

- A trap (four zero bytes on riscv64, `udf` on AArch64) becomes a call of `__zust_trap` that does not return
  (`jal ra` / `bl`), as rustc's panics are. NoCompiler rejects a trap on any path a safe function can reach.
- A call through the GOT becomes a direct call, and a GOT address load a PC-relative one, as a linker relaxes them.
  riscv64: `auipc; ld; jalr` → `auipc ra; jalr ra` (`R_RISCV_CALL_PLT`) and a `nop`. AArch64: `adrp; ldr; ..; blr`
  → `nop; nop; ..; bl` (`R_AARCH64_CALL26`) when the instructions between have no register field that could be
  the address register (a conservative test).
- A `%pcrel_lo` relocation (riscv64), which names the label of its `auipc`, gets a local symbol at that label.
- zustc's names for its own functions (`\u{1}f99`) become `zust_f99`: an assembler reads `f99` as a register.
- A function's name is found in zustc's x86-64 object: the one symbol whose bytes are the code the backend
  returned, except at relocations. Functions with the same code (two `drop_in_place`s) are left out.

## Assumptions

- A zustc function that is called right before `__zust_trap` (zustc reports the panic, then traps) is given the
  contract "does not return" (`where false` on exit), as NoCompiler's Rust frontend assumes of rustc's `noreturn`
  panics. That is not checked. Any other callee has no contract, so its call is rejected.
- zustc passes `&[T]` as the address of its (pointer, length) pair. The contracts borrow that pair with its words as
  fields: `σ ↦ bytes[16] ro {0: int(p), 8: int(n)}, p ↦ bytes[n] ro`.
- The result is about the AArch64 / RV64 code. The x86-64 code zustc ships is made from the same minclif recording by
  another backend; NoCompiler has no x86-64 model, so that backend is not covered.
- On AArch64 there is no `out x0: int` in the contracts: the checker requires a known value for an `int` result, and
  a value loaded from memory has none there.
- Only NoCompiler's Rust checker is run. Its Lean proof (`safe prove`) needs Lean 4 v4.35.0 (`lake`), which this
  script does not install.
