# Design notes: a prepared interface of a dependency crate (rmeta)

Date: 2026-12-06

A serde application (a domain model with `#[derive(Serialize, Deserialize)]` written out with serde_json) builds
under zago since [mizchi/zust#1175](https://github.com/mizchi/zust/pull/1175), and its output is byte for byte
cargo's. On it, zago is slower than cargo in most measurements (cold build 8.8 s against 5.2 s, a build after
editing one fn 1.5 s against 0.3 s, a no-op `check` 6.8 s against 0.05 s). This report records where a zust crate's
time goes when it uses dependencies, why most of it is the same work in every crate and every build, what rustc's
rmeta does instead, and the options and questions to decide before any work.

## What a crate does with its dependencies today

`Session::build_workspace_in` (`crates/core/src/session/build.rs`) prepares every crate first:

- The crate's source is expanded (macro_rules!, derives through the proc macro's dylib) and cached in
  `<crate>.prep`, with its **interface** (`crates/syntax/src/stub.rs`: the expanded source with the bodies of
  non-generic fns made `{ loop {} }`; generic fns, generic impls, traits, `const fn` and fns returning
  `impl Trait` keep theirs).
- `.fp2` hashes the crate's own expansion and the items of its dependencies' interfaces reachable by name from it:
  an unchanged crate is not compiled again.

A crate that is compiled gets one source text (`ws_source`): its own expansion, then each dependency's interface
(transitive dependencies included), with the items its names do not reach blanked out. `Session::analyze` then runs
the whole front end on that text, every time:

```
own expansion + dependencies' interfaces ──▶ prep (flatten modules, rename, hoist, resolve uses)
   ──▶ split into items ──▶ prelude selection ──▶ item summaries (cached by item hash) ──▶ Program ──▶ refs
   ──▶ per reachable fn: cached? ── miss ──▶ type check, lower, Cranelift
```

Only the last step is incremental at the level of fns. Everything before it is proportional to the size of the
dependencies' interfaces, not to the crate's own code or to what changed.

### Measured

zustc's phases (`ZUSTC_PROF=1 zustc build <workspace> --time -j 1`) for the binary crate of the serde application,
after editing one fn, and for a binary with nothing of its own but one derived struct and one `serde_json::to_string`:

| | serde app (own 340 items) | one struct (own 9 items) |
|---|---:|---:|
| items: own / dependencies / prelude | 340 / 7,200 / 2,781 | 9 / 7,189 / 2,731 |
| prep | 530 ms | 582 ms |
| split | 30 ms | 35 ms |
| prelude | 62 ms | 65 ms |
| summaries | 46 ms | 47 ms |
| Program | 226 ms | 204 ms |
| refs | 112 ms | 128 ms |
| **the crate in all** | **1,198 ms** (43 fns compiled) | **1,155 ms** (56 fns compiled) |

About 1.0 s of the 1.2 s is the same for both: it is the cost of using serde and serde_json, paid by every build of
every crate that uses them, whatever changed. cargo's build after the same edit takes 0.30 s (rustc's incremental
query cache), and its no-op `check` 0.05 s.

The same cost repeats down the graph in a cold build: serde_json prepares serde_core's and serde's interfaces
(4,583 items, prep 484 ms), and the binary all of them again (7,200 items, prep 576 ms). `zago check` analyzes every
crate this way and keeps nothing between runs, hence 6.8 s for a no-op.

Instruction counts of a cold build of the whole workspace (callgrind, `-j 1`, 44.4 G instructions):

| part | share | where |
|---|---:|---|
| prep | 34% | `flatten_modules_fix_in` 17.6%, `rename_module_collisions_pass` 15.2% (inclusive); `assoc_binding_key` 9.8% and `tokenize` 9.3% (self) |
| parse and summaries | ~8% | `parse_and_summarize` |
| constant evaluation | ~10% | `eval_t_in`, `ast_consteval` (zmij's and itoa's tables) |
| type check and lowering (acg) | 8–15% | |
| code generation | ~21% | `lower` 11%, Cranelift 10% |
| trait solving | < 2% | `solver::*`, `assoc_of*`, `trait_default_const` together |

Trait solving is not where the time goes; text passes over the dependencies' interfaces are.

## What rustc does

rustc writes a crate's metadata (`.rmeta`) once, when it compiles the crate: the types, signatures, trait impls and
the MIR of generic and inline fns, in a binary form with an index, decoded lazily, only for what a dependent asks.
A dependent never reads its dependencies' source, and pipelining starts it as soon as the rmeta exists, before the
dependency's code generation.

zust's interface is the same idea in text: it is made once, but each dependent parses and analyzes it again from
the start.

## Options

### D. Make the text passes cheaper (independent of the rest)

`assoc_binding_key` (`crates/syntax/src/lexer.rs`) scans back from each candidate identifier to the bracket that
encloses it: quadratic in the worst case, 9.8% of the cold build on its own. A table of each token's enclosing open
bracket, made once per pass, answers it in constant time. The other hot spots of prep (`tokenize`, which several passes
run over the text, 9.3%; `StrSearcher` 5.5%; `chunk_range` 4.4%) are worth the same look.

- Removes: an estimated 10–20% of prep, everywhere (one-crate programs too).
- Risk: low. Each pass's output stays the same, which the existing tests check.

### A. A prepared interface: prep's output per crate, made once

Prep the crate's interface in the crate's own view (itself and its dependencies, the names and aliases it gives
them), when the crate is prepared, and keep the result next to `.prep` (`<crate>.rmeta`): the flattened text, its
item table (the split: offsets, hashes, identifiers) and the line map. A dependent then preps only its own
expansion and appends its dependencies' prepared interfaces, pruned by the same reachability as today, and splits
only its own text.

What makes this sound: a dependency's flattened text must not depend on the crate that uses it. It is designed
that way already: `rename_module_collisions_in` always names a crate module's items `crate__Name` "so that it is the
same symbol whichever crates it is compiled with", and each dependency's range already sees only itself and its
transitive dependencies (`ws_source`'s visibility ranges). The parts to check are the alias entries
(`owner:alias=crate`), the cfg, and any pass that reads the whole joined text (prelude selection reads the names of
everything, and stays per crate).

- Removes: prep and split of the dependencies' part: about 0.6 s of the 1.2 s above, in every crate that has
  dependencies, in builds, checks and zust-analyzer alike.
- Keeps: the text pipeline, the existing caches and keys, the store (`.rmeta` joins `.o` and `.prep` in an entry).
- Risk: medium. A mode that preps the joined text both ways and compares them (`ZUSTC_RMETA_VERIFY`, on in the
  tests) catches a pass that depends on the dependent.

### B. A binary interface: the dependencies' Program, made once

Keep, per crate, what the passes after prep make of its interface: the item summaries (already cached by hash),
its part of the Program tables (signatures, structs, traits, impls, associated types and their bounds, layouts) and
its part of the reference graph. A dependent loads its dependencies' parts and adds its own.

- Removes: in addition to A, most of Program, refs, summaries and prelude: about 0.35 s more of the 1.2 s.
- Requires: serializing `Program` (tens of tables, interned types (`Ty::Struct(sid)`, `intern_assoc`), lazily
  made indexes (`assoc_index`, `deref_types`, `assoc_bound_traits`), and tables made from all the traits at once
  (`multi_trait_methods`, `blanket_bounds`)); renumbering the ids when parts are merged; `Program` built in parts,
  where it is now built once from every item.
- Risk: high. Most of sema assumes one Program built from the whole program.

### C. A resident process

Keep the analysis of the dependencies in memory between builds: a zago server that holds the Program of each
crate's dependencies and forks per build (copy on write), as zust-analyzer already keeps a `Session` per
workspace.

- Removes: the same as B for an edit build, with no format to design.
- Does not help: a cold build, CI, the first build after starting.
- Risk: medium, mostly the server's lifecycle (staleness, several projects, memory).

### Expected effect on the serde application (estimates)

| | now | D | D + A | D + A + B (or C) |
|---|---:|---:|---:|---:|
| binary crate after an edit | 1.2 s | ~1.1 s | ~0.6 s | ~0.25 s |
| zustc's part of a cold build | 4.5 s | ~4.0 s | ~3.3 s | ~2.8 s |
| no-op `zago check` | 6.8 s | ~6.0 s | ~4 s | ~1.5 s |

The no-op `check` also needs a check cache of its own (a crate whose `.fp2` and diagnostics are unchanged is not
analyzed); that is a separate, smaller change, and the column for B assumes it.

## Questions

### 1. The order

- (a) D, then A, then decide B or C with A measured.
- (b) B directly.
- (c) C directly.

Recommendation: (a). D is small and helps every program; A removes the largest part with the text pipeline kept,
and its invariant is one the code already aims for; B is the largest change in sema, and A's numbers say how much of
it is left to win.

### 2. What `<crate>.rmeta` holds, and its key

- The prepared text, the item table, the line map (and macro spans where `.prep` keeps them).
- Key: `.prep`'s key, and the crate's view (the names and aliases of its dependencies, transitively) and the
  settings prep reads (cfg, edition).
- Written beside `.prep`, in the store's entry with `.o` and `.prep`.

Recommendation: as listed; text, not binary, for A (the same text prep makes today, so a mismatch is a diff).

### 3. Verifying the invariant

Recommendation: `ZUSTC_RMETA_VERIFY=1` preps the joined text both ways and fails on a difference; on in the
workspace tests and in cratebench's CI job, for one release after A lands.

### 4. Measuring

Recommendation: add the serde application to cratebench (cold, edit, check, against cargo) and a KPI line for the
edit of its binary crate (instruction counts), so the gain of each step is measured where it was found.

## Decision

Decided on 2026-12-06: **D, then A, then B. C is dropped.**

The decision takes in Alexey Kladov's post on Rust Glancer (2026-08-21; read in TechFeed's summary), where rust-analyzer's
author takes stock of its design: it runs every dependency through the same fine-grained incremental machinery
(Salsa) as the code being edited, where it should have read the dependencies' compiled `.rmeta` and switched to full
analysis only when the user opens a dependency's source. A plan for that ("rmeta-transparent") was written down and
never finished. What that changes here:

- **Two layers, decided up front.** The crate being compiled (or edited, in zust-analyzer) keeps today's
  fine-grained pipeline and per-fn cache. Its dependencies are a compact, read-only layer on disk. A is not that
  layer: a dependent still runs summaries, Program and refs over every dependency's text in every build. B is the
  target; A is the step that makes and checks the invariant B also needs (a dependency's prepared interface does not
  depend on the crate that uses it), with `ZUSTC_RMETA_VERIFY`.
- **No resident process.** C keeps the dependencies' analysis in memory, which is the cost rust-analyzer is paying
  (and it does not help a cold build or CI).
- **Made once per version, not once per build.** A registry crate does not change: its interface goes into
  `ZUST_STORE` under a content key and is shared across projects, as `.o` and `.prep` are today.
- **Read lazily.** B's format has an index by name, so a dependent decodes the items its names reach and nothing
  else (today it reads every dependency's text in full, then prunes it).
- **One layer for build, check and zust-analyzer.** zust-analyzer reads the same interfaces and analyzes a
  dependency's source in full only when it is opened; the LSP session KPI measures it.
- **Plain arrays for the text passes.** D makes one token array that prep's passes share, where each pass now
  tokenizes the text again, and answers `assoc_binding_key` from a table of enclosing brackets.
- **Finish each step.** `ZUSTC_RMETA` becomes the default in the same series that adds it, once the verify mode
  passes on the tests and cratebench, and the old path is then removed. Each step adds or moves a KPI line.

Not taken now: running fewer proc macros in check and zust-analyzer (as Sorbet declares the effect of
metaprogramming in shims instead of running it). It would need a table of each derive's effect and would stop
reporting errors inside generated code, and it is outside this work.

Questions 2–4 are taken as recommended.

## Next

1. D: one token array for prep's passes and `assoc_binding_key` in constant time, measured on the KPI.
2. A behind `ZUSTC_RMETA=1` with `ZUSTC_RMETA_VERIFY`; the default once the verify mode passes.
3. B: the binary, indexed interface in the store, read by build, check and zust-analyzer; the serde application in
   cratebench and a KPI line for the edit of its binary crate.
