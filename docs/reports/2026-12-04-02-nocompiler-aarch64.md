# NoCompiler on AArch64: zustc's AArch64 code, and what a macOS port would need

Date: 2026-12-04

Follows [2026-12-04-01](2026-12-04-01-nocompiler-spike.md), which checked zustc's RV64 code with NoCompiler. zustc
runs on Linux x86-64 only, so it is not known to work on macOS (Apple Silicon, AArch64). This report moves the spike
to AArch64, which NoCompiler also models (with DeepMind's arm64 semantics), and lists what a macOS port of zustc
would need.

The spike is in [formal/nocompiler/](../../formal/nocompiler/README.md); the tool is now `zust-ncspike
<aarch64|riscv64>` (it was `zust-rvspike`), and `formal/nocompiler/run.sh` checks both targets. zustc's code is not
changed.

## Changes to the spike

- `build.rs` makes the copied Cranelift backend compile for the chosen ISA, and maps AArch64's relocations to their
  ELF kinds.
- AArch64's code needs the same kind of changes as RV64's: a trap (`udf`) becomes `bl __zust_trap`, and a call
  through the GOT (`adrp; ldr; ..; blr`) becomes `bl`. zustc's code often puts an argument move between the `ldr`
  and the `blr`, so the `blr` is looked for in the next instructions, as long as none of them has a register field
  that could be the address register.
- The function names: the first version matched a function's x86-64 code to an `x86.o` symbol allowing 8 differing
  bytes, and so took `sum_raw_oob` for `sum_raw` (their code differs in one byte). Now each x86-64 function ends
  in an eight-byte NOP whose displacement is the index of its recording, so a symbol names exactly one recording.

## Results

| function | riscv64 | aarch64 |
|---|---|---|
| `sum` (loop over `&[u64]`) | checked | rejected: `profile` |
| `read_at` (bounds-checked read of `&[u8]`) | checked | rejected: `profile` |
| `get_nocheck` (unchecked read) | rejected: `mem-bounds` | rejected: `mem-bounds` |
| `get_off_by_one` (`i <= len`) | rejected: `mem-bounds` | rejected: `mem-bounds` |
| `sum_raw` (loop over a raw pointer and a length) | checked (1.4 ms) | checked (0.9 ms) |
| `sum_raw_oob` (reads one past the end) | rejected: `mem-bounds` | rejected: `mem-bounds` |

Every checked function's text matched its object's bytes (`safe verify-text`).

NoCompiler's AArch64 checker (as of `cd025e2`) does not support capabilities with fields. A load does not take a
field's value, and no store (the stack included) or call is allowed while one is held ("a store with a capability
whose validity reads memory (fields, tokens) is not in the AArch64 profile yet"). zustc passes `&[T]` as the address
of its (pointer, length) pair, so a slice's contract needs fields (`σ ↦ bytes[16] ro {0: int(p), 8: int(n)}`). So no
slice function can be checked on AArch64: `sum` and `read_at` stop at the `stp` of x29/x30 in their prologue
(`profile`), and `get_nocheck` and `get_off_by_one` stop at their read (`mem-bounds`) because the pointer loaded from
σ is not known to be `p`. A correct read stops there too, so on AArch64 these four verdicts do not tell safe code from
unsafe code. A C function over `struct { const unsigned char *p; unsigned long n; } *` that reads `p[i]` after
`i < n` and calls a `noreturn` function otherwise, compiled by clang 18 (`-O1`), is rejected the same way on AArch64
(at the in-bounds `ldrb`) and checked on RV64. rustc passes a slice in two registers, so its slice contracts need no
fields; a `&Vec<T>` or a struct holding a pointer would. The RV64 checker supports fields (loads, stores, calls).

A second difference: NoCompiler's AArch64 checker requires a known value for an `int` result, and a value loaded from
memory has none there, so the AArch64 contracts leave out `out x0: int`.

## How much of zustc's code AArch64 takes

The 50 programs in `examples/` built with `zust-ncspike aarch64`: 4983 functions, none that Cranelift's AArch64
backend failed to compile. The code was not run (there is no AArch64 object writer, linker line or runtime yet), so
this says only that the lowering covers what zustc records.

## What a macOS port would need

| part | now | for macOS on Apple Silicon |
|---|---|---|
| code generation | minclif (x86-64 only) or Cranelift for the host | Cranelift for AArch64 (as here); minclif stays x86-64 |
| calling convention | `CallConv::SystemV` hard-coded in `crates/clif` | `AppleAarch64` (x18 reserved, its own rules for variadic and stack arguments) |
| object file | `minclif::write_object` writes x86-64 ELF | Mach-O (symbols with a leading `_`, its relocation kinds) |
| link | `cc` with wild / mold / lld / ld | `cc` (ld64) and libSystem |
| runtime (prelude) | over libc, but with Linux's details | a layer per OS: `std::env::args` reads `/proc/self/cmdline`; threads use the futex syscall (202); `__errno_location` (macOS: `__error`); `struct stat` / `dirent` laid out as on x86-64 Linux; `pipe2` / `accept4`, Linux's socket numbers and abstract socket names |
| CI | Linux | a macOS arm64 runner |

On AArch64, NoCompiler's result can be about the code zustc ships: the bytes that go into a Mach-O object can also be
wrapped in an ELF object for `safe skeleton`. On x86-64 it can only be about a second lowering of the same recording.

## What is left (decisions)

- The slice ABI: passing `&[T]` / `&str` in two registers, as rustc does, would take the fields out of the contracts
  and so put slice functions inside NoCompiler's AArch64 profile. That is a change across acg, the
  backends and the self-host.
- Whether to ask NoCompiler's authors for field capabilities on AArch64 (loads that take a field's value, stores and
  calls while one is held), as the RV64 checker has them.
- Whether, and in what order, to start the macOS port above.
- Contract generation from zustc's types, as in the previous report.
