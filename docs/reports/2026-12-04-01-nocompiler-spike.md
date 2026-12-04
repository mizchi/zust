# NoCompiler: checking zustc's RV64 code for memory safety (spike)

Date: 2026-12-04

zustc's own checks are partial (README, TODO.md): its borrow check passes 329 of 355 of rustc's compile-fail tests,
and privacy and parts of the unsafe boundary are not checked. [NoCompiler](https://github.com/h5i-dev/NoCompiler)
(commit `cd025e2`) is a typed assembly checker: it checks memory safety (bounds, use after free, double free) of
machine code against function contracts, and its soundness is proved in Lean 4 against an RV64 (and AArch64)
machine semantics. It trusts neither the compiler nor the tool that writes the annotations. This report asks
whether it can cover part of what zustc does not check, and whether its guarantee can be carried over to zustc.

The spike is in [formal/nocompiler/](../../formal/nocompiler/README.md); `formal/nocompiler/run.sh` runs it again.
zustc's code is not changed.

## What NoCompiler covers, and what it does not

| zustc's gap | does NoCompiler help |
|---|---|
| crates zustc rejects (TODO.md's crate priorities: mismatched types, missing methods and prelude types, parser, trait solver) | no: it checks compiled code, it does not compile any |
| programs zustc accepts that rustc rejects (borrow check, privacy, unsafe) | in part: when the accepted program's code is not memory safe |
| bugs in zustc's code generation | in principle (it can prove two functions' code equivalent), but only on RV64 / AArch64 |

Its limits as of `cd025e2`: RV64 and AArch64 only (no x86-64); arguments that are integers, raw pointers, references
to integers and integer arrays, and slices; no recursion, function pointers, linked structures, threads or floating
point. On its Rust-100 benchmark (40 selected functions) it proves 55–65%. Its Rust frontend takes the contracts
from rustc's MIR (nightly, `rustc_private`).

The issue NoCompiler shows as rustc accepting a use after free (rust-lang/rust#160525, a `Box` freed inside an
index expression) is rejected by `zustc check` at the source:

```
error: uaf.rs:3:22: use of moved value: `arr[..][..]` (moved at 4:21)
```

and the control case (the array borrowed instead of moved) passes.

## Method

zustc's backend is a function pointer (`Options::backend`), and its Cranelift backend rebuilds the minclif recording
that acg made. `zust-rvspike` passes a backend that returns zust_clif's x86-64 result unchanged and also compiles
the same recording with Cranelift for riscv64 (`build.rs` copies `crates/clif` and changes the ISA and the
relocation kinds). The RV64 code of each function is written into one ELF relocatable object; a function's name is
found from the x86-64 object (the symbol whose bytes are the code the backend returned).

NoCompiler's `safe skeleton` writes one function of an object as assembly text tied to its bytes. The contract is
added as `#:` lines, `safe check` checks it, and `safe verify-text` confirms that the checked text is the object's
code.

Four changes make Cranelift's riscv64 code readable by NoCompiler (RV64IM + Zba + Zbb, no C):

- a trap (four zero bytes) becomes `jal ra, __zust_trap`, a call that does not return, as rustc's panics are;
- a call through the GOT becomes a direct call (`R_RISCV_CALL_PLT`), and a GOT address load a PC-relative one;
- a `%pcrel_lo` relocation, which names its `auipc`'s label, gets a local symbol there;
- zustc's names `\u{1}fN` become `zust_fN` (an assembler reads `f99` as a register).

zustc passes `&[T]` as the address of its (pointer, length) pair, unlike rustc (two registers). NoCompiler's fields
express it: `σ ↦ bytes[16] ro {0: int(p), 8: int(n)}, p ↦ bytes[n] ro`.

## Results

Every function of the example (34, the prelude's included) compiled to RV64. With hand-written contracts
(`examples/slices.contracts`):

| function | what it does | verdict |
|---|---|---|
| `sum` | a loop over `&[u64]` (loop invariant written by hand) | checked (16 queries, 0.4–0.7 ms); text matches the object (120 bytes) |
| `read_at` | `if i < xs.len() { xs[i] }` | checked (11 queries, 0.3–0.4 ms); text matches the object (88 bytes) |
| `get_nocheck` | `*xs.as_ptr().add(i)` with no check | rejected: `[mem-bounds] no capability provably covers the 1-byte access at p + i` |
| `get_off_by_one` | `if i <= xs.len()` | rejected the same way; the checker's facts show `n - i >= 0`, not `n - i > 0` |

The checker itself takes well under a millisecond per function here. The ~10 s per function of NoCompiler's
Rust-100 benchmark is its whole pipeline (rustc build, contract generation, Lean).

The Lean proof (`safe prove`) was not run: installing the Lean toolchain (elan) was not done in this session.

## Can the guarantee be carried over to zustc?

NoCompiler's Lean development is built on its machine semantics. The type language itself (`Typed/Lang.lean`)
imports `Spec` → `Adequacy` → `Step` → `Env` → `Machine` (RV64). The AArch64 port reuses part of `Typed/` but adds
about 23,000 lines under `A64/` and vendors DeepMind's arm64 semantics. So:

- **x86-64** (what zustc ships): needs a formal x86-64 semantics and proofs of the size of the AArch64 port.
- **minclif's IR** (checking before the backend): needs a formal semantics of the IR and the proofs redone.

Neither uses the Lean proofs as they are. They are used as they are only if the checked code is RV64 (or AArch64):
a second lowering of the same minclif recording, as in this spike. What that covers:

- covered: front-end and lowering faults that make memory-unsafe code (a false accept of the borrow check that
  leads to a use after free, a missing bounds check), since both backends lower the same recording;
- not covered: faults of the x86-64 backends (minclif's emitter, Cranelift's x86-64 lowering), leaks (TODO.md's
  runtime items), privacy;
- NoCompiler's own limits apply (types, heap, calls), and zustc's allocator would need contracts.

## What is left

- Generating the contracts from zustc's types (integers, `&[int]`, `&int` arguments), so that zustc can write the
  annotated RV64 text itself. Loop invariants are the hard part: NoCompiler's Rust frontend infers them from MIR and
  LLVM. Whether to do this is to be decided.
- Contracts for zustc's allocator, to check functions that use the heap (`Box`, `Vec`).
- Running `safe prove` (Lean 4 v4.35.0).
- Adding rust#160525 and its control case to `tests/security/` as regression tests.
