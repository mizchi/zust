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

On AArch64, NoCompiler (as of the pinned commit) does not support capabilities with fields: a load does not take a
field's value, and no store or call is allowed while one is held. zustc passes `&[T]` as the address of its
(pointer, length) pair, so a slice's contract has fields, and no slice function can be checked there: the
`mem-bounds` rejections of `get_nocheck` and `get_off_by_one` on AArch64 would happen for a correct read too
(a C function over `struct { const u8 *p; size_t n; } *` compiled by clang is rejected the same way, and
checked on RV64).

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
- A function's name comes from zustc's x86-64 object: the spike appends an eight-byte NOP to each x86-64 function,
  whose displacement is the index of the recording, so each symbol names exactly one recording.

## Assumptions

- When every reference to a panic reporter is a call immediately followed by the trap sequence, the spike checks
  the reporter and trap as a single non-returning operation. The reporter's implementation is outside the checked
  code. NoCompiler rejects other calls without a contract.
- zustc passes `&[T]` as the address of its (pointer, length) pair. The contracts borrow that pair with its words as
  fields: `σ ↦ bytes[16] ro {0: int(p), 8: int(n)}, p ↦ bytes[n] ro`.
- The result is about the AArch64 / RV64 code. The x86-64 code zustc ships is made from the same minclif recording by
  another backend; NoCompiler has no x86-64 model, so that backend is not covered.
- On AArch64 there is no `out x0: int` in the contracts: the checker requires a known value for an `int` result, and
  a value loaded from memory has none there.
- Only NoCompiler's Rust checker is run. Its Lean proof (`safe prove`) needs Lean 4 v4.35.0 (`lake`), which this
  script does not install.
