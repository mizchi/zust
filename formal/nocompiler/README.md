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
| `sum`, `read_at` | checked | rejected (`cfg`, see below) |
| `get_nocheck`, `get_off_by_one` | rejected (`mem-bounds`) | rejected (`mem-bounds`) |
| `sum_raw` | checked | checked |
| `sum_raw_oob` | rejected (`mem-bounds`) | rejected (`mem-bounds`) |

zustc passes `&[T]` in two registers, its pointer and its length, so a slice's contract is the bytes the pointer
points to (`p ↦ bytes[n] ro`), with no fields. That matters on AArch64: NoCompiler (as of the pinned commit) does not
support capabilities with fields there (a load does not take a field's value, and no store or call is allowed while
one is held). With the two registers, the reads of `sum` and `read_at` are proved inside the slice and the
out-of-bounds reads of `get_nocheck` and `get_off_by_one` are rejected where they read (`the 1 bytes at p + i are
not inside a held capability`). `sum` and `read_at` still stop at their last instruction: the trap after the
bounds-check panic is a call (`bl __zust_trap`), and the AArch64 checker takes no call as a function's last
instruction, even one whose callee does not return (`cfg`); the RV64 checker does. (Until zustc passed `&[T]` as the
address of its (pointer, length) pair, the contracts needed fields, and no slice function could be checked on
AArch64; a C function over `struct { const u8 *p; size_t n; } *` compiled by clang is rejected the same way.)

## What the spike changes in Cranelift's code

NoCompiler reads RV64IM + Zba + Zbb with no compressed instructions (and its AArch64 profile), and the relocations
a compiler writes for a call or a PC-relative address. Cranelift's output needs these changes:

- A trap (four zero bytes on riscv64, `udf` on AArch64) becomes a call of `__zust_trap` that does not return
  (`jal ra` / `bl`), as rustc's panics are. NoCompiler rejects a trap on any path a safe function can reach.
- A call through the GOT becomes a direct call, and a GOT address load a PC-relative one, as a linker relaxes them.
  riscv64: `auipc; ld; jalr` → `auipc ra; jalr ra` (`R_RISCV_CALL_PLT`) and a `nop`, or with instructions between
  the `ld` and the `jalr`, `nop; nop; ..; jal ra` (`R_RISCV_JAL`). AArch64: `adrp; ldr; ..; blr` → `nop; nop; ..; bl`
  (`R_AARCH64_CALL26`). Instructions between are allowed when none branches or has a register field that could be
  the address register (a conservative test).
- A `%pcrel_lo` relocation (riscv64), which names the label of its `auipc`, gets a local symbol at that label.
- zustc's names for its own functions (`\u{1}f99`) become `zust_f99`: an assembler reads `f99` as a register.
- A function's name comes from zustc's x86-64 object: the spike appends an eight-byte NOP to each x86-64 function,
  whose displacement is the index of the recording, so each symbol names exactly one recording.

## Assumptions

- When every reference to a panic reporter is a call immediately followed by the trap sequence, the spike checks
  the reporter and trap as a single non-returning operation. The reporter's implementation is outside the checked
  code. NoCompiler rejects other calls without a contract.
- zustc passes `&[T]` in two registers (pointer, length). The contracts borrow the bytes it points to:
  `p ↦ bytes[n] ro` with the pointer and the length as two arguments.
- The result is about the AArch64 / RV64 code. The x86-64 code zustc ships is made from the same minclif recording by
  another backend; NoCompiler has no x86-64 model, so that backend is not covered.
- On AArch64 there is no `out x0: int` in the contracts: the checker requires a known value for an `int` result, and
  a value loaded from memory has none there.
- Only NoCompiler's Rust checker is run. Its Lean proof (`safe prove`) needs Lean 4 v4.35.0 (`lake`), which this
  script does not install.
