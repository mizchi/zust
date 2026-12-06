# Survey notes: forge, and what zustc can take from it

Date: 2026-12-06

[forge](https://github.com/0xtlt/forge) (commit `350e754`) is a code generation backend for rustc
(`-Zcodegen-backend`) written in Rust. It replaces LLVM, and comes with a `forge` CLI that wraps Cargo and shares
compiled crates through a content-addressed store. This report compares it with zustc, and lists what zustc could
take from it. Tracking issue: [mizchi/zust#1049](https://github.com/mizchi/zust/issues/1049).

## How the two differ

| | forge | zustc |
|---|---|---|
| front end | rustc's (parse, typeck, borrowck, MIR optimizations, monomorphization) | its own (lexer, parser, type inference) |
| back end | MIR → its own SSA IR → about 60 optimizer passes → its own instruction selection and encoders (AArch64, x86-64, wasm32) | acg records a minclif instruction sequence, which Cranelift or minclif turns into machine code |
| aim | run time and binary size of release builds, against LLVM | the edit-and-rebuild loop: rebuild time, peak memory, cache size, binary size |
| unit of incrementality | the crate (a Cargo unit), looked up in a store shared by every checkout | the function, in a cache next to the output |

forge's optimizer passes (inlining, SROA, CSE with load forwarding, LICM, loop promotion, vectorizers, `fastpath`
shrink-wrapping, `heap2stack`, devirtualization and so on, see `crates/forge-opt/README.md`) all work on its own IR.
zustc has no IR of that kind: `-O` inlines small functions at the syntax tree stage
(`crates/typeck/src/acg/p9_inline.rs`) and leaves GVN and LICM to Cranelift's e-graph. So the passes do not carry
over as they are. What does carry over is at the level of caches, objects and linking.

## What zustc already has

| forge | zustc |
|---|---|
| identical code folding in the object writer (`forge-object/src/fold.rs`), anonymous data merged | ICF of instances and of anonymous data (`emit_object` in `crates/core/src/session/build.rs`) |
| the whole-program object stored by key, so relinking an unchanged program skips code generation | a build whose object is unchanged does not link |
| `FORGE_LAZY_LIBS`: a library object no link loads is not compiled | only reachable functions are parsed, checked and compiled |
| `FORGE_NO_ALLOC_REDIRECT`: executables call `malloc` / `free` directly | the prelude calls `malloc` directly |
| a dep-info entry per configuration, so a no-op build stays a no-op | `<output>.stamp` (borrowed from blaze) |

## Candidates

Measured on 2026-12-06 (zustc 0188bce) on gen1000 (`python3 bench/gen.py 1000`) and `bench/rt`.

| | what (forge's idea) | effect | size |
|---|---|---|---|
| A | a single-crate build does not keep `<output>.o`. It is kept only so the next build can compare the new object with it byte by byte; a hash in the stamp does the same (forge leaves a hash id next to each output) | gen1000: `g.o` is 379 KiB, `g.cache` 387 KiB. The KPI "build cache on disk" counts only `.cache`, so the real disk use is about twice the KPI | small |
| B | compress the cache with an LZ4-like codec written in the repository, without external crates (forge keeps its LTO IR as LZ4 blocks) | gzip -1: gen1000's cache 396 KB → 55 KB (generated code, optimistic); `bench/rt` strings and sort about 60 KB → 27 KB (2.2x). A no-op build stops at the stamp; an edit build pays for decompression | medium |
| C | merge functions that differ only in a few constants or symbols, through a shared body that takes them as arguments (forge's `merge_funcs.rs`, param merge). ICF folds only identical code | binary size, not measured. Hard on machine code: it would have to be done on the recording | large |
| D | write wasm modules with minimal LEB128 immediates, deduplicate types, give the most called functions the low indices (forge-wasm's `shrink.rs`). `write_module` is zustc's own linker but keeps 5- and 10-byte padded immediates | wasm size only, not measured | medium |
| E | tell Cranelift which blocks are cold: those that end in a panic or a trap (forge's `layout` pass puts them last) | run time with `-O` only | small |
| F | a store shared by projects and worktrees, keyed by content, for per-crate outputs (dependencies across projects; workspace crates across worktrees, with the workspace path remapped) | cold builds of a second project or a new worktree. Probably the largest effect | large: the key, panic path strings, gc and integrity checks need a design |
| G | inline single-call-site functions, with a cost model (forge's inliner: constants free, calls 2 + args/2) | run time with `-O`. Conflicts with per-function cache keys | medium |

Not taken: forge's IR passes (no IR), its jobserver shared by every build of the machine (zago builds in process),
its cache of C objects for build scripts (few crates zago builds need it).

## Next

A and E first: small, with clear effects and no design decisions. B after a prototype measured with the KPIs. F
would be designed together before any work. C, D and G later.

## Results of A and E

- **A, done.** `<output>.o` is written for the linker and removed after it (`--keep-obj` keeps it). The cache keeps
  the hash of the object the output was linked from and the output's stat stamp right after the link
  (`Session::build` in `crates/core/src/session/build.rs`), so an unchanged object still skips the link. gen1000
  leaves `g`, `g.cache`, `g.link` and `g.stamp`, 379 KiB less than before. Two behaviours change: a link is no
  longer skipped when the output was touched or replaced since (the old check only asked that the output be no older
  than the object), and `--no-cache` always links. Workspace builds (`zustc build`, zago) keep their per-crate `.o`:
  they are the link's inputs and the next build's fingerprint.
- **E, not needed.** Cranelift 0.137 already lays out a block that ends in `trap` as cold
  (`Function::is_effectively_cold`, used by `BlockLoweringOrder`), and every block acg marks cold (its
  `set_cold_block` is a stub) ends in a trap. Marking them explicitly changed no byte of the `-O` binaries of
  `examples/` and `tests/acg/` (about 830 programs), so the change was dropped.

## B and F

- **B, not taken.** Measured with a prototype: LZ4 of the whole cache file compresses gen5000's cache 6.8x but real
  code only 1.8x, and costs 5.5% more instructions in an edit build (compressing and decompressing every build). Per
  entry it compresses 1.15–1.28x. A table of names would save 15–20% on real code; recorded in
  [mizchi/zust#1064](https://github.com/mizchi/zust/issues/1064) and closed as not planned.
- **F, designed.** See [the design notes](2026-12-06-02-shared-store-design.md): what the outputs depend on today,
  kache, the result of putting kache in front of zago, and the questions to decide.
