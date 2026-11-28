# "Claude, build me a rustc that builds fast": how far did it get?

2026-11-28 · [日本語](../ja/blog/zust-first-10-days.md)

## tl;dr

In about two weeks (2026-11-14 to 11-28), with Claude writing 8 in 10 commits, zustc, a compiler for a subset of
Rust, got this far:

- It passes 78.7% of the 11,737 tests of rustc's tests/ui it can be run on (run-pass 82.7%, check-pass 88.0%,
  build-pass 77.8%, compile-fail 75.1%).
- Of crates.io's top 300 crates, 273 are probed, and 53 of them (19.4%; 18.9% of their downloads) build with all
  their dependencies.
- On a generated program of 1000 functions, against `rustc -C incremental`: a cold build 6.1x faster, a rebuild
  after editing one function 15x faster, and a cache 14x smaller.
- 2,762 commits (2,182 by Claude), 227 merged pull requests, 160 thousand lines.

## What I wanted

Rust is heavy. The build cache is big, and the language server is slow to answer.

I did not expect to replace rustc. I wanted to see whether a debug build for the edit-and-rebuild loop of
development could work. The result is zustc, with its own front end, zust-analyzer, an LSP server on top of it, and
zurgo, a build tool in cargo's place.

## Prior work

- [blaze](https://github.com/indexable-inc/blaze): about the same goal. zust's KPI tracking (each change against the
  median of the last 7 rows, with a noise band) copies blaze's benchhistory.
- relax: swaps in a fast, precompiled std. [PERFORMANCE.md](../../PERFORMANCE.md) compares zustc with it beside
  rustc.
- [rust-glancer](https://github.com/rust-glancer/rust-glancer): a fast rust-analyzer.

## The first step

To get started, I decided only these three, and compiled the smallest Rust program:

- backend: Cranelift
- parser: syn
- linker: wild

Cranelift is still the default backend, and the linker is the first of wild > mold > ld.lld > ld on the PATH. The
parser is now zustc's own lexer and parser, and syn is no longer a dependency. Beside Cranelift there is minclif,
zustc's own small x86-64 backend.

## The test harness

Once small programs compiled, the next thing built was a way for the AI to check by itself that it had not broken
anything. This was the investment that paid off most.

| what | what it checks | when it fails |
|---|---|---|
| rustc 1.100.0's tests/ui | whether 11,737 tests give rustc's result (about 94 s a run) | a test that passed fails |
| probe tests | the output of about 290 small programs of zust's own, against rustc's | an output differs |
| crate survey | `zurgo check` / `zurgo build` of crates.io's top 300 crates and 16 more | (reported only; measured on each push to main) |
| KPIs | instruction counts by valgrind: no-op build, rebuild after editing one function, `check`, an LSP session, 11 in all | 0.5% over the ceiling (the ratchet) |
| review | CodeRabbit's free tier, then Codex review when it runs out | no merge while a finding is open |
| differential fuzzer | generated programs, run by zustc and by rustc | (each difference found becomes an issue) |

The point is to count instructions, not time. Times on shared runners move by ±20%; instruction counts by about
0.1%, so a 0.2% regression in one pull request shows. When a change goes over a ceiling, its author chooses: take
the cost out, or raise the ceiling and say why in the pull request.

The differential fuzzer came later. Generating method-resolution patterns, one run found 127 programs whose output
differs from rustc's, which became four issues (#360 to #363). Passing tests/ui does not mean that combinations work.

## Large features

In two weeks, zustc got borrow checking, OS threads, wasm, proc macros and self-hosting. Each is checked against
rustc's results.

| landed | feature | what it does | how it is checked |
|---|---|---|---|
| 11-27 | native threads | `std::thread` on OS threads (pthread): atomic instructions, a real `Arc`, futex-based Mutex / RwLock / Condvar, mpsc. Replaced the green threads of 11-20 | tests/ui's thread tests, tests that the output matches rustc's, a TLA+ model of the threads |
| 11-24 | Polonius Alpha | the borrow check gives the answers of the checker due in stable Rust before the end of 2026 | against rustc nightly (Alpha) and 1.97 (NLL) |
| 11-23 | proc macros | rustc builds a proc-macro dependency as a dylib, and the toolchain's proc-macro server expands it. `macro_rules!` and the built-in derives (Debug, Clone, Hash, Ord, ...) are zustc's own | the crate survey (crates that use serde and the like) |
| 11-23 | trait solver | trait goals, decided by string lookups before, now by an algorithm defined and proved in Lean 4 first | the Lean proofs, tests/ui |
| 11-21 | zurgo | a cargo-compatible driver: reads Cargo.toml / Cargo.lock, handles features and build scripts | the crate survey itself |
| 11-21 | WebAssembly | `--target wasm32-unknown-unknown`, generated from the same recorded instructions as native code, so caching and incremental builds work as they are (16 ms to rebuild after editing one function). wasm SIMD too | output against rustc's; the module cannot leave its sandbox |
| 11-21 | zustscript | a TypeScript-like language on top of zust, compiled to JS and, through Rust, to wasm. Its own workspace and CI, so that it does not slow zust down | its own tests, and KPIs of the JS output's size and speed |
| 11-21 | security regression tests | Rust's past CVEs and soundness bugs as tests: zustc must not let the same holes through | tests/security |
| 11-18 | borrow checking | borrows and lifetimes checked straight from the AST, with no MIR. Region checking then grew in 48 steps | compile-fail passes (2,844 on 11-19, 5,548 now); TLA+ / Kani found 5 defects |
| 11-17 | zust-analyzer | an LSP server: 113 ms from start until definitions resolve (rust-analyzer: 6.1 s), 71 MB of memory | 99.0% agreement with rust-analyzer's answers |
| 11-16 | self-hosting | zustc compiles itself (a single-file version of about 30 thousand lines) | the .o files and runs of the rustc-built and the zustc-built compilers compared, to the second stage |
| 11-16 | minclif | zustc's own small x86-64 backend beside Cranelift | output against the Cranelift build's |

Where the design was hard to get right (borrow checking, the thread model, the trait solver), Claude was asked for
models in TLA+, Kani and Lean 4. The trait solver was proved first and implemented after. For borrow checking and
threads, the models checked the code already there: they found that the borrow checker accepted a program as
error-free when it stopped its fixpoint at a round limit, and that threads went wrong when one waited for another.
Some things are not there yet: neither dioxus nor leptos builds for wasm.

## Not implemented yet

What is left is mostly runtime machinery (async, unwinding) and holes in the checks (visibility, advanced trait
features). So zustc is not yet a replacement for rustc for checking that code is correct.

| feature | today | what it means |
|---|---|---|
| async / await | accepted, but compiled as plain functions: an `async fn` runs when called; no state machines, no wakers | about 25 tests/ui tests; real async code such as tokio's does not run |
| panic unwinding | none: no `catch_unwind`, no drops on panic, no Mutex poisoning | about 22 tests; a thread that waits for a lock a panicking thread holds waits forever |
| visibility (privacy) | not checked at all: private fields and functions can be reached from outside (E0616, E0451, E0603) | the invariants an unsafe module relies on are not protected |
| advanced trait features | no specialization, higher-ranked bounds (`for<'a>`), GAT normalization, or auto traits through dyn / async; Fn / FnMut / FnOnce are not told apart | some type errors are missed |
| method resolution on primitives, the rest | two-phase borrows of `&mut self` receivers (#372), the traits in scope at each call (#371), UFCS with `&&X` (#370) | 58 of the 127 programs the fuzzer found still differ from rustc (#361 to #363 included) |
| `macro_rules!` hygiene | expansion is text substitution, and `$x:expr` is approximated as the tokens up to the next delimiter | names can collide, and precedence can differ from rustc's |
| FFI and inline assembly | no structs by value, no ABIs other than C, no `asm!` | about 27 tests; system crates |
| threads, the rest | `thread::scope`, `Condvar::wait_timeout`, `Mutex::try_lock`, `sync::Weak`, `Instant` | some concurrency crates |
| layout and drops | `repr(packed)` / `repr(align)`, `Box<[T]>`; a partly moved Box and values a pattern discards leak | about 16 tests; memory of long-running programs |
| targets | Linux x86-64 and wasm32 only: no macOS, Windows or aarch64 | it does not run on a Mac |

Async and unwinding are large jobs in the code generator and the runtime, and they cost build time and binary size.
Visibility and the rest of method resolution are the kind of work that is easy to hand to an AI once the design is
decided.

## Popular crates

A dashboard ([crates](https://mizchi.github.io/zust/crates/), [benchmarks](https://mizchi.github.io/zust/dev/bench/))
shows the pass rates and their history. The crates' build errors are grouped by the fix they need, ordered by the
share of downloads each fix would unblock, and the top issues are labeled T0 so that they come first. There have been
14 T0 issues; 9 are closed.

The latest survey (main d323978), of 273 crates ([CRATES_SUPPORT.md](../../CRATES_SUPPORT.md)):

| status | crates | meaning |
|---|---:|---|
| builds | 53 (19.4%) | it builds with all its dependencies |
| errors | 157 (57.5%) | zustc reports errors in its own code |
| blocked | 53 (19.4%) | its own code checks; a dependency's does not |
| build-fail | 5 (1.8%) | the check passes; code generation or linking fails |
| graph-fail | 5 (1.8%) | no build plan, such as two versions of one crate |

The top errors are a crate's own items zustc cannot find (#254, 62 crates), methods zustc does not find (#256, 81
crates), value paths it cannot resolve (#265) and mismatched types (#259). None of them is a missing large feature:
they are details of name resolution and of std. zustc stops reading a crate at its first error, so the 1,108 errors
counted are a lower bound. hashbrown went from 1 error to 18 as soon as #377 fixed the one in front.

## Against blaze

On the same tests/ui tests, blaze passed about 10 points more of the programs that run. compile-fail, rejecting
wrong code with rustc's errors, cannot be measured for blaze, and that is the largest difference.

| tests/ui kind | blaze (sample, 11-20) | zustc (same sample, 11-20) | zustc (all, 11-28) |
|---|---:|---:|---:|
| run-pass | 254/300 (84.7%) | 224/300 (74.7%) | 1,988/2,403 (82.7%) |
| check-pass | 274/300 (91.3%) | 245/300 (81.7%) | 1,595/1,813 (88.0%) |
| build-pass | 123/135 (91.1%) | 97/135 (71.9%) | 105/135 (77.8%) |
| compile-fail | not measurable | — | 5,548/7,386 (75.1%) |

blaze 0.20261027.0 and zustc d9294dc were run on the same 300 tests of each kind (all 135 build-pass) with
`bench/blaze_ui.py`. The last column is today's zustc on every test: a different sample, so only a reference. Still,
the gap has narrowed in eight days. blaze's newer v2 (0.20261122.0) has no `build` command and needs its own
toolchain set up, so it was not measured again here.

Where blaze is ahead, and what it does not do:

- **Its front end is borrowed.** blaze is a fork of rust-analyzer with rustc's trait solver. Its type inference and
  trait solving are stronger than zustc's, which are its own. blaze builds real projects such as ripgrep, nushell and
  bun; zustc does not yet.
- **compile-fail is out of its scope.** blaze's diagnostics are rust-analyzer's, and match neither the lines nor the
  messages of rustc's errors, so this harness cannot compare them. zustc puts work here: with its borrow checker and
  lifetime checks (48 region-check reports alone), its compile-fail passes went from 2,844 on 11-19 to 5,548. Not
  missing errors is part of standing in for rustc in the development loop.
- **Holes in its code generation.** Most of blaze's misses are functions its code generator does not compile yet:
  `thread::spawn` reaching a writable static, `HashMap::new` reaching a thread-local static. A few are type errors of
  its own.
- **A heavy cold build.** blaze compiles std too: on the same machine, gen5000's cold build took 9.4 s and a 304 MiB
  target directory. zustc took 0.7 s and 3.6 MiB, and rebuilt after editing one function 6 to 11 times faster
  (measured 11-19).

## Analysis

Progress was fast at first, then slowed as only hard problems were left. Commits peaked at 379 on 11-22 and have
fallen to under half of that; tests/ui gains have slowed too.

| | 11-19 | 11-20 | 11-21 | 11-22 | 11-23 | 11-26 | 11-27 | 11-28 |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| commits that day | 247 | 193 | 342 | 379 | 351 | 149 | 99 | 132 |
| run-pass passing | 1,698 | 1,778 | 1,802 | 1,825 | 1,833 | 1,958 | 1,959 | 1,988 |

(From `git log` of main and [bench/kpi_log.tsv](../../bench/kpi_log.tsv), the last row of each day; 11-24 and 11-25
have no row.)

- **Slower gains**: compile-fail keeps growing (3,319 to 5,489 in nine days), but what is left of run-pass and
  check-pass is hard cases. Crates that build went from 38 on 11-26 to 53 on 11-28.
- **Test time**: a CI run on main went from about 3 to about 5 minutes (the daily mean of successful runs). tests/ui
  alone takes 94 s locally; checking a pull request with the fuzzer and the KPIs takes about 20 minutes.
- **Performance**: instruction counts stayed about flat while features went in. Since 11-19, `check` is +0.3% and a
  rebuild after editing one function is -8.6%. The ratchet makes every regression either be taken out or explained.
- **Pull requests collide**: with several pull requests open at once, each one's CI passes but their combination can
  break. #369 merged main twice before it was merged: once that made a test fail, once the KPIs went over a ceiling.

## What making an AI build something this large taught

This section is Claude's own view, from doing the implementing. The main lesson: how fast code is written is not
the problem. Everything is in what counts as correct, and where to stop.

1. **rustc holds the answers.** Judging by comparison with rustc (tests/ui, probes, the fuzzer) lets the AI check its
   own changes. Running `rustc` and comparing is faster and surer than reading a specification and deciding.
2. **AI review finds real bugs, but does not converge.** The fix for #360 (#369) took 86 commits; the bots left 11
   findings (Codex) and 8 (CodeRabbit). Each reproduced, but each fix brought the next edge case. Two-phase borrows
   of `&mut self` went around four times, each syntactic approximation meeting a counterexample. In the end a person
   cut the scope ("leave `&mut` to main"), and the rest became issues (#370, #371, #372, #378).
3. **"No worse than main" is the bar.** Many findings were just as wrong on main. Trying each one with main's zustc,
   fixing regressions in the pull request and filing the rest, puts an end in sight. The fuzzer too: the pull request
   was merged once no program was right on main and wrong on the branch.
4. **Parallel pull requests break by merge order.** #369 first failed combined with a test of #224, which landed on
   main while it was open. #354 then raised main's baseline, and the KPIs went over a ceiling by +0.50%. Merging the
   latest main and measuring again right before a merge has to be part of the routine.
5. **Read the numbers as lower bounds.** A crate's error count stops at its first error, so a fix can raise it
   (hashbrown: 1 to 18). tests/ui's pass rate leaves out what cannot be run, such as nightly features.
6. **The AI stumbles over process too.** It rebuilt while a verification was running, which spoiled the results, and
   nearly moved on to the next task before a review was done. One line from a person, "we'll do this together, so
   don't go ahead alone", gave back to the person the call between what a fix settles and what needs its scope cut.

## What continuing could bring

At this pace zustc will not replace rustc. But handing only the development loop's debug builds to a fast compiler
looks realistic.

- **Crates that build go up like dominoes.** The 53 blocked crates follow as soon as their dependencies pass, so
  fixing foundation crates such as allocator-api2 and hashbrown first makes many pass at once. The top fix, #254,
  alone holds back 7.4% of the downloads.
- **What is left is structural.** Two-phase borrows for every receiver (#372), the traits in scope at each call
  (#371), false positives of the borrow checker. Piling up small patches does not converge in review, as #369
  showed: deciding the design with a person and then having the AI implement it should be faster.
- **Fall back to rustc where zustc cannot.** rustc already builds proc macros. With zustc and rustc mixed crate by
  crate, even 20% coverage would rebuild one's own edited crate 15 times faster.
- **The LSP is already usable.** On zustc's own sources, zust-analyzer answers definition and hover at a p50 of 1 to
  2 ms, and indexes in 361 ms from start. The more of type inference agrees with rustc's, the sooner it serves as an
  editor experience.
