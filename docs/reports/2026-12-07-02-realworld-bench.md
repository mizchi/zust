# Real-world benchmark apps: where zago is slow on application-shaped code

Date: 2026-12-07

The other benchmarks build generated code (`bench/gen*.py`) or a few crates with no dependencies of their own. So
they reach little of what real programs make zustc do: proc-macro expansion, the code serde's and thiserror's derives
generate, async lowering, and dozens of crates in one build. This report adds four application-shaped programs over
popular crates (`cratebench/realworld/apps/`) and a script that measures their builds (`bench/realworld.py`), and
reports what they show.

In short: on the small apps zago is close to cargo. Once the crate graph grows (tokio, regex, chrono, tracing), an
edit of one line costs 7-17x what cargo's incremental build costs, and almost all of it is zustc's own work on the
dependencies' text. The proc-macro server and the linker are a few percent at most.

## The apps

Each app pins every crate (Cargo.toml and Cargo.lock), is not a member of zust's Cargo workspace, and prints a
deterministic output. Its `expected.txt` is the output of rustc's build.

| app | lines | crates | dependencies | what it exercises | run under zago |
|---|---:|---:|---|---|---|
| `derive` | 380 | 8 | serde, serde_json | `#[derive(Serialize, Deserialize)]` on about 25 types with the common attributes (rename, rename_all, default, skip_serializing_if, tag, untagged, alias) | pass |
| `errors` | 320 | 4 | thiserror, anyhow | error enums with `#[error]`, `#[from]`, `#[source]`, `transparent`; `?` with `From`; `context`, `bail!`, `ensure!`, downcasting | pass |
| `async` | 321 | 14 | tokio (`sync`), futures | async fns, spawned tasks on futures' `LocalPool`, channels, `Mutex` / `RwLock` / `Semaphore`, select, stream combinators | crash (mizchi/zust#1338) |
| `service` | 471 | 26 | the above, plus regex, chrono, tracing, indexmap | a task-tracker service over five modules: JSON API, regex routing, `#[instrument]`, chrono dates, hand-written serde impls | pass |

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
for every process the build starts: zago (zustc runs inside it), the toolchain's proc-macro server, rustc and the
linker. The counts are split by process. The stages of an edit-app build come from `ZUSTC_PROF` and `zago --time`.
The same scenarios are then timed with cargo (rustc's debug profile, incremental) in a copy of the app.

The counts are taken in builds under valgrind only, after one that is not counted. zustc keys its caches by the
compiler's identity (the stat of `/proc/self/exe`), which under valgrind is valgrind's. So a build under valgrind that
follows a native one compiles every crate's functions again, and so does a native build after one under valgrind.
(A first version of the script counted the edit builds right after native ones. Its counts were 3-4x these, mostly
the dependencies compiled again, and the build scripts ran again in those builds.)

Machine: 4 cores (Intel Xeon @ 2.30 GHz), shared, so times move by 10-30% from run to run; instruction counts move by
well under 1%. zago and zustc at main `cba676e`; rustc 1.100.1 for cargo and for the proc-macro server.

## Results

Times (zago) and cargo's times on the same apps:

| app | cold (s) | no-op (ms) | edit-app (ms) | edit-type (ms) | cargo cold (s) | cargo no-op (ms) | cargo edit-app (ms) | cargo edit-type (ms) |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| async | 10.9 | 299 | 3609 | 3588 | 5.3 | 60 | 264 | 543 |
| derive | 8.6 | 117 | 1376 | 2139 | 5.2 | 48 | 698 | 1123 |
| errors | 3.9 | 84 | 227 | 263 | 3.2 | 60 | 222 | 264 |
| service | 21.8 | 421 | 6313 | 6524 | 7.2 | 56 | 368 | 572 |

zago's time over cargo's:

| app | cold | no-op | edit-app | edit-type |
|---|---:|---:|---:|---:|
| async | 2.0x | 5.0x | 13.7x | 6.6x |
| derive | 1.6x | 2.4x | 2.0x | 1.9x |
| errors | 1.2x | 1.4x | 1.0x | 1.0x |
| service | 3.0x | 7.5x | 17.2x | 11.4x |

Instructions (millions) by process:

| app | scenario | zago | rustc | link | proc-macro server |
|---|---|---:|---:|---:|---:|
| async | no-op | 2017 | 18 | | |
| async | edit-app | 27203 | 29 | 52 | 8 |
| async | edit-type | 27201 | 29 | 52 | 8 |
| derive | no-op | 241 | 18 | | |
| derive | edit-app | 9577 | 29 | 58 | 207 |
| derive | edit-type | 12214 | 29 | 58 | 207 |
| errors | no-op | 36 | 18 | | |
| errors | edit-app | 484 | 29 | 44 | 24 |
| errors | edit-type | 626 | 29 | 44 | 25 |
| service | no-op | 2997 | 18 | | |
| service | edit-app | 47561 | 29 | 122 | 65 |
| service | edit-type | 47590 | 29 | 122 | 66 |

("rustc" is zago's queries of the toolchain: `rustc -vV` and `rustc --print sysroot`, and one more on an edit.)

Where an edit-app build's time goes (ms):

| app | (prepare) | (fp2) | prep | split | prelude | summaries | program | refs | app crate | link |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| async | 1221 | 34 | 615 | 45 | 148 | 70 | 253 | 308 | 1746 | 20 |
| derive | 141 | 20 | 348 | 97 | 54 | 32 | 100 | 88 | 986 | 20 |
| errors | 68 | 1 | 7 | 1 | 4 | 5 | 7 | 3 | 41 | 22 |
| service | 1447 | 76 | 1749 | 306 | 292 | 113 | 361 | 693 | 4281 | 33 |

`(prepare)`, `(fp2)`, `app crate` and `link` are zago's (`--time`); `app crate` is the whole of zustc's work on the
app crate, and prep to refs are the stages of it (`ZUSTC_PROF`) that take the most time.

## Findings

### 1. An edit costs what the dependencies cost, not what the edit costs

errors (4 crates) is on par with cargo. service (26 crates) takes 6.3 s for a one-line edit in `fn main`, where cargo
takes 0.37 s, and zago runs 47.6 G instructions for it. The app crate is 471 lines; the time goes to work over the
dependencies' text, redone on every edit:

- `(prepare)` (1.4 s in service, 1.2 s in async): zago re-prepares and re-expands the dependency crates' text for the
  stale crate.
- `prep` (1.7 s) and `refs` (0.7 s) inside zustc run over the whole program text, the dependencies' included.

In async and service, edit-type costs the same as edit-app (within 0.1% in instructions): a doc comment on a type
redoes no more than a line in `fn main`, and no less. In derive and errors, where the type has proc-macro derives,
edit-type costs 25-30% more: the derives' expansion is redone and the code it generates checked again.

Prepared interfaces of the dependency crates (`ZUSTC_RMETA`, mizchi/zust#1264, merged today) aim at this. In a run
of its own (times move between runs), derive's edit-app went from 1591 ms without it to 1200 ms with it, async's
`(prepare)` hardly moved (1311 to 1248 ms), and service did not build: regex-automata stops with `unsupported item`.
Both are on mizchi/zust#1287, which tracks making it the default.

### 2. Proc macros are not where the time goes

The proc-macro server runs 207 M instructions in derive's edit build (2% of the build), 24 M in errors' (4%), and
8-65 M in async's and service's (under 0.2%). What costs is the code the derives generate. derive's app crate is
380 lines and takes 1.0 s in zustc: serde's expansion of about 25 types. cargo's edit-type in derive (1123 ms) is also
its slowest edit build of the four apps, so this is the derives' cost in rustc too, and zago is 1.9x it there.

### 3. A no-op build is 5-7.5x cargo's with tokio in the graph

The no-op takes 299-421 ms (2-3 G instructions) in async and service, against cargo's 56-60 ms. A no-op opens 950
source files of the dependencies (491 of them tokio's): a crate's freshness key is the hash of its configured text,
so zago loads every crate's text, resolves its modules and applies `cfg`, every time, where cargo compares mtimes.
About 80 ms more are the two rustc queries above, which cargo caches in `target/.rustc_info.json`.
Filed as mizchi/zust#1353.

### 4. Smaller costs on every edit

An edit build starts the proc-macro server, and queries rustc three times (about 40 ms each through rustup's proxy
here). The link of the program is 20-33 ms.

### 5. Cold builds are 1.2-3x cargo

A cold build builds the proc-macro crates with rustc (as cargo does) and every other crate with zustc. service, with
its 26 crates, is the furthest from cargo (21.8 s against 7.2 s).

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
