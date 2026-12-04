# formal/nocompiler/

zustc's RV64 code checked for memory safety by [NoCompiler](https://github.com/h5i-dev/NoCompiler), a typed
assembly checker whose soundness is proved in Lean 4 against an RV64 machine semantics. It trusts neither the
compiler nor whoever writes the annotations, so it can check a compiler like zustc whose own checks are partial.
Background and results: [docs/reports/2026-12-04-01-nocompiler-spike.md](../../docs/reports/2026-12-04-01-nocompiler-spike.md).

This is a spike: nothing here is part of the zust workspace or of the zustc build, and the contracts are written by
hand.

```bash
formal/nocompiler/run.sh
```

It clones NoCompiler at a pinned commit into `NoCompiler/` (or uses `NOCOMPILER=/path/to/nocompiler`), builds it
and `zust-rvspike`, and prints one line per function with its verdict. It fails unless every verdict is the
expected one.

| path | what |
|---|---|
| `rvspike/` | `zust-rvspike <src.rs> <outdir>`: builds the program with zustc as usual, and also compiles each function's minclif recording with Cranelift for riscv64 into `<outdir>/rv64.o`. `build.rs` copies zustc's Cranelift backend (`crates/clif`) and retargets it; the build fails if an edit no longer applies |
| `check.py` | for each expected verdict: `nocompiler safe skeleton` (the function as text tied to the object's bytes), the contract added as `#:` lines, `safe check`, and `safe verify-text` for a checked function |
| `examples/slices.rs` | `sum` and `read_at` (memory safe), `get_nocheck` and `get_off_by_one` (out-of-bounds reads in `unsafe`) |
| `examples/slices.contracts` | their contracts, loop invariants and expected verdicts |

## What rvspike changes in the RV64 code

NoCompiler reads RV64IM + Zba + Zbb with no compressed instructions, and the relocations a compiler writes for a
call or a PC-relative address. Cranelift's riscv64 output needs four changes:

- A trap (four zero bytes) becomes `jal ra, __zust_trap`, a call that does not return, as rustc's panics are.
  NoCompiler rejects `unimp` on any path a safe function can reach.
- A call through the GOT (`auipc; ld; jalr`) becomes a direct call (`auipc ra; jalr ra` with `R_RISCV_CALL_PLT`,
  then a `nop`), and a GOT address load becomes PC-relative (`ld` → `addi`), as a linker relaxes them.
- A `%pcrel_lo` relocation, which names the label of its `auipc`, gets a local symbol at that label.
- zustc's names for its own functions (`\u{1}f99`) become `zust_f99`: an assembler reads `f99` as a register.

## Assumptions

- A zustc function that is called right before `__zust_trap` (zustc reports the panic, then traps) is given the
  contract "does not return" (`where false` on exit), as NoCompiler's Rust frontend assumes of rustc's `noreturn`
  panics. That is not checked. Any other callee has no contract, so its call is rejected.
- zustc passes `&[T]` as the address of its (pointer, length) pair. The contracts borrow that pair with its words as
  fields: `σ ↦ bytes[16] ro {0: int(p), 8: int(n)}, p ↦ bytes[n] ro`.
- The result is about the RV64 code. The x86-64 code zustc ships is made from the same minclif recording by another
  backend; NoCompiler has no x86-64 model, so that backend is not covered.
- Only NoCompiler's Rust checker is run. Its Lean proof (`safe prove`) needs Lean 4 v4.35.0 (`lake`), which this
  script does not install.
