# Real-world benchmark apps: where zago is slow on application-shaped code

Date: 2026-12-07

The other benchmarks build generated code (`bench/gen*.py`) or a few crates with no dependencies of their own. So
they reach little of what real programs make zustc do: proc-macro expansion, the code serde's and thiserror's derives
generate, async lowering, and dozens of crates in one build. This report adds four application-shaped programs over
popular crates (`cratebench/realworld/apps/`) and a script that measures their builds (`bench/realworld.py`), and
reports what they show.

In short: on the small apps zago is close to cargo. Once the crate graph grows (tokio, regex, chrono, tracing), an
edit of one line costs 7-18x what cargo's incremental build costs, and almost all of it is zustc's own work on the
dependencies' text. The proc-macro server and the linker are a few percent at most.

## The apps

Each app pins every crate (Cargo.toml and Cargo.lock), is not a member of zust's Cargo workspace, and prints a
deterministic output. Its `expected.txt` is the output of rustc's build.

| app | lines | crates | dependencies | what it exercises | run under zago |
|---|---:|---:|---|---|---|
| `derive` | 380 | 8 | serde, serde_json | `#[derive(Serialize, Deserialize)]` on about 25 types with the common attributes (rename, rename_all, default, skip_serializing_if, tag, untagged, alias) | pass |
| `errors` | 320 | 4 | thiserror, anyhow | error enums with `#[error]`, `#[from]`, `#[source]`, `transparent`; `?` with `From`; `context`, `bail!`, `ensure!`, downcasting | pass |
| `async` | 321 | 14 | tokio (`sync`), futures | async fns, spawned tasks on futures' `LocalPool`, channels, `Mutex` / `RwLock` / `Semaphore`, select, stream combinators | crash (mizchi/zust#1338) |
| `service` | 470 | 26 | the above, plus regex, chrono, tracing, indexmap | a task-tracker service over five modules: JSON API, regex routing, `#[instrument]`, chrono dates, hand-written serde impls | pass |

Where zustc cannot build a usual way of writing something yet, the app writes it another way, and the comment there
names the issue (the list is [below](#bugs-found)). tokio's runtime (`rt`) does not build yet
(mizchi/zust#743), so the apps use tokio's `sync` only.

## How it is measured

`python3 bench/realworld.py [APP ...] [--reps N] [--no-valgrind] [--no-cargo] [--json PATH] [--markdown PATH]`, from
the repository root after `cargo build --release -p zustc -p zago`. For each app, in a fixed work directory
(`~/.cache/zust-realworld`, so that paths, which go into the build, do not move the counts):

| scenario | what |
|---|---|
| cold | `zago build` with no target directory: every crate, and rustc builds the proc-macro crates (time only) |
| run | the program's output against `expected.txt` |
| no-op | the same build again |
| edit-app | a line added at the start of `fn main` (an edit in the app's own code) |
| edit-type | a doc comment added to a type with derives (a derive's input changes, so its expansion is redone) |

Each scenario is timed (the median of 3 builds). With valgrind, its instructions are counted with cachegrind, at -j 1,
for every process the build starts: zago (zustc runs inside it), the toolchain's proc-macro server, rustc, build
scripts and the linker. The counts are split by process. The stages of an edit-app build come from `ZUSTC_PROF` and
`zago --time`. The same scenarios are then timed with cargo (rustc's debug profile, incremental) in a copy of the app.

Machine: 4 cores (Intel Xeon @ 2.30 GHz), shared, so times move by 10-30% from run to run; instruction counts move by
well under 1%. zago and zustc at main `cba676e`; rustc 1.100.1 for cargo and for the proc-macro server.

## Results

Times (zago) and cargo's times on the same apps:

| app | cold (s) | no-op (ms) | edit-app (ms) | edit-type (ms) | cargo cold (s) | cargo no-op (ms) | cargo edit-app (ms) | cargo edit-type (ms) |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| async | 9.4 | 317 | 3261 | 3485 | 5.0 | 51 | 213 | 456 |
| derive | 7.9 | 133 | 1591 | 1877 | 5.1 | 52 | 626 | 1079 |
| errors | 4.0 | 94 | 226 | 251 | 2.6 | 58 | 222 | 247 |
| service | 21.8 | 403 | 6685 | 6907 | 7.7 | 59 | 375 | 556 |

zago's time over cargo's:

| app | cold | no-op | edit-app | edit-type |
|---|---:|---:|---:|---:|
| async | 1.9x | 6.2x | 15.3x | 7.6x |
| derive | 1.6x | 2.6x | 2.5x | 1.7x |
| errors | 1.6x | 1.6x | 1.0x | 1.0x |
| service | 2.8x | 6.8x | 17.8x | 12.4x |

Instructions (millions) by process:

| app | scenario | zago | rustc | link | proc-macro server | build scripts |
|---|---|---:|---:|---:|---:|---:|
| async | no-op | 2017 | 18 | | | |
| async | edit-app | 73252 | 105 | 93 | 8 | 2 |
| derive | no-op | 241 | 18 | | | |
| derive | edit-app | 36886 | 128 | 266 | 207 | 3 |
| errors | no-op | 36 | 18 | | | |
| errors | edit-app | 2379 | 167 | 85 | 24 | 4 |
| service | no-op | 2997 | 18 | | | |
| service | edit-app | 142736 | 233 | 372 | 65 | 6 |

(edit-type counts are within 0.1% of edit-app's for every app. "rustc" is zago's queries of the toolchain,
`rustc -vV` and `rustc --print sysroot`, and on an edit also the probes the build scripts compile with rustc:
anyhow's, thiserror's and proc-macro2's feature checks.)

Where an edit-app build's time goes (ms):

| app | (prepare) | (fp2) | prep | split | prelude | summaries | program | refs | app crate | link |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| async | 1311 | 40 | 676 | 56 | 177 | 57 | 202 | 270 | 1778 | 23 |
| derive | 214 | 24 | 332 | 103 | 61 | 36 | 107 | 100 | 1094 | 23 |
| errors | 78 | 1 | 10 | 2 | 6 | 7 | 9 | 4 | 55 | 25 |
| service | 1512 | 68 | 1792 | 277 | 312 | 131 | 405 | 864 | 4498 | 38 |

`(prepare)`, `(fp2)`, `app crate` and `link` are zago's (`--time`); `app crate` is the whole of zustc's work on the
app crate, and prep to refs are the stages of it (`ZUSTC_PROF`) that take the most time.

## Findings

### 1. An edit costs what the dependencies cost, not what the edit costs

errors (4 crates) is on par with cargo. service (26 crates) takes 6.7 s for a one-line edit in `fn main`, where cargo
takes 0.38 s. The app crate is 470 lines; the time goes to work over the dependencies' text, redone on every edit:

- `(prepare)` (1.5 s in service, 1.3 s in async): zago re-prepares and re-expands the dependency crates' text for the
  stale crate.
- `prep` (1.8 s) and `refs` (0.9 s) inside zustc run over the whole program text, the dependencies' included.

edit-type costs the same as edit-app in every app (within 0.1% in instructions): a doc comment on a derived type
redoes no more than a line in `fn main`, and no less.

Prepared interfaces of the dependency crates (`ZUSTC_RMETA`, mizchi/zust#1264, merged today) aim at this. With it
set, derive's edit-app goes from 1591 to 1200 ms, but async's `(prepare)` hardly moves (1311 to 1248 ms), and service
does not build: regex-automata stops with `unsupported item`. Both are on mizchi/zust#1287, which tracks making it
the default.

### 2. Proc macros are not where the time goes

The proc-macro server runs 207 M instructions in derive's edit build, and 8-65 M in the others: under 1% of the
build. What costs is the code the derives generate. derive's app crate is 380 lines and takes 1.1 s in zustc: serde's
expansion of about 25 types. cargo's edit-type in derive (1079 ms) is also its slowest edit build of the four apps,
so this is the derives' cost in rustc too, and zago is 1.7x it there.

### 3. A no-op build is 5-7x cargo's with tokio in the graph

The no-op takes 317-403 ms (2-3 G instructions) in async and service, against cargo's 51-59 ms. A no-op opens 950
source files of the dependencies (491 of them tokio's): a crate's freshness key is the hash of its configured text,
so zago loads every crate's text, resolves its modules and applies `cfg`, every time, where cargo compares mtimes.
About 80 ms more are the two rustc queries above, which cargo caches in `target/.rustc_info.json`.
Filed as mizchi/zust#1353.

### 4. Smaller costs on every edit

Every build that is not a no-op runs every build script again (4 in errors) and starts the proc-macro server. The
build scripts' own run is 2-6 M instructions, and the rustc probes they start again (anyhow's, thiserror's and
proc-macro2's feature checks) are 100-230 M: small next to the rest, but cargo runs a build script again only when
its `rerun-if-changed` inputs change. The link of the program is 23-38 ms.

### 5. Cold builds are 1.6-2.8x cargo

A cold build builds the proc-macro crates with rustc (as cargo does) and every other crate with zustc. service, with
its 26 crates, is the furthest from cargo (21.8 s against 7.7 s).

## Bugs found

Writing the apps found these; each app avoids them, and the comment at the workaround names the issue.

| issue | what | where it bites |
|---|---|---|
| mizchi/zust#1337 | extension traits shadow inherent methods and std's `FnMut::call_mut` (futures' `AsyncWriteExt::write`, `FnMut1::call_mut`) | async, service |
| mizchi/zust#1338 | miscompile: cloning an `Rc` made by `Default::default()` segfaults (futures' `LocalPool`) | async (the crash at run time) |
| mizchi/zust#1339 | miscompile: `self.0.fmt(f)` under a `D: Debug` bound calls `Display::fmt` when `D` has both | service |
| mizchi/zust#1340 | miscompile: `u128::from_str_radix` calls num-traits' `Num::from_str_radix`, which recurses (any graph with chrono) | service |
| mizchi/zust#1341 | `E::A { 0: x }` for tuple variants is rejected (thiserror's `#[from]` on tuple variants) | errors, service |
| mizchi/zust#1342 | serde: an enum inside a variant of an internally tagged enum does not build | derive |
| mizchi/zust#1343 | `fn main() -> anyhow::Result<()>` is rejected | service |
| mizchi/zust#1344 | false E0277 `[u8]` size in uuid and tracing once the crate graph grows | service |
| mizchi/zust#1345 | unresolved value paths: `<K as Ord>::cmp`, `tokio::macros::support::poll_fn` (`tokio::select!`) | async, service |
| mizchi/zust#1346 | false E0515 in hashbrown's scopeguard when an `IndexMap` is cloned | service |
| mizchi/zust#1347 | futures-util: `FutureExt::boxed`'s output, `join_all`'s `FromIterator` | async |
| mizchi/zust#1348 | inference gaps in async and stream code | async, service |
| mizchi/zust#1349 | zustc panics at `types_enc.rs:25:72` writing its build cache (futures' `buffered`) | async |
| mizchi/zust#1350 | false "cannot move out of an indexed place" for `caps["id"].to_string()` | service |
| mizchi/zust#743 (comment) | tokio: `rt` does not build; `mpsc::Receiver::recv` does not either | async, service |
| mizchi/zust#250 (comment) | std has no `LazyLock` | service |

## Next

- Run `bench/realworld.py` in the KPI workflow (a separate PR), so that changes to the edit builds of these apps show
  up as the other KPIs do.
- As the issues above are fixed, write the apps the usual way again (tokio's runtime, `tokio::select!`,
  `#[serde(tag)]` with enums inside, `fn main() -> Result<()>`): each workaround is one more feature the benchmark
  does not reach yet.
