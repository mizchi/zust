# cratebench/survey: the top crates of crates.io

Which of crates.io's 1000 most used crates zustc builds, the errors left in each, and which packages to fix first. The
top ranks are a required tier that must all keep building; the rest are measured only (see
[Crate support ratchet](#crate-support-ratchet)). The results are in [CRATES_SUPPORT.md](../../CRATES_SUPPORT.md) and on
the [dashboard](https://mizchi.github.io/zust/crates/).

Nothing is vendored: the sources come from crates.io, and each probe is laid out in a temporary directory.

```bash
cargo build --release -p zustc -p zago
python3 cratebench/survey/survey.py run                 # every crate of crates.tsv (about an hour on 4 cores)
python3 cratebench/survey/survey.py run tokio serde     # some of them (the others' results are kept)
python3 cratebench/survey/survey.py run --tests         # also the own tests of the crates that build
python3 cratebench/survey/survey.py report              # CRATES_SUPPORT.md again from results.json
python3 cratebench/survey/survey.py native --top 300   # require zustc proc macros at every rank
python3 cratebench/survey/survey.py verify              # CI ratchet: the required tier and the protected profiles
```

## Files

| file | what | written by |
|---|---|---|
| `crates.tsv` | the crates: the top N by recent downloads, then `extra.tsv`'s; rank, name, version, downloads, kind, category, features. Its first line says when each part of the ranks was taken | `survey.py list [--top N] [--extend]` |
| `extra.tsv` | extra crates and feature profiles, including profiles applied to an existing top-N row | by hand |
| `issues.tsv` | the fixes with a tracking issue: a regex on an error's text, the issue (`N` while open, `(N)` once closed), the fix's name | by hand, when an issue is filed or closed |
| `Cargo.lock`, `Cargo-2.lock` | the probes' locks: the probes resolved as one workspace into `Cargo.lock`, and the few whose pins cannot go with the others' (two crates of the list that need different versions of a third, or link one native library) into `Cargo-2.lock`, resolved after. A probe new to the lock that pins another compatible version of a package it has goes there too, so that adding crates does not move the versions of the ones listed before. Each probe takes the versions of its lock | `survey.py lock [--fresh]` |
| `results.json` | each crate's result, each package's errors, and what the report derives from them (priorities, error kinds, dependencies, the next tier's plan) | `survey.py run` / `report` |
| `history.tsv` | one row per survey on main | `run --history` (CI) |
| `passing.txt` | the ratchet: `top N`, the required tier, and the crate profiles that must pass on their survey target | the main-branch survey (`ratchet.py`) |

`list` and `lock` change what is measured, so run them on purpose and commit what they write: a new list or new
versions move the numbers as much as zustc does. `list --extend` keeps the crates listed as they are (rank, version,
downloads) and appends the most downloaded crates the list does not have yet: the list grows without changing what
the ratchet protects. A plain `list` ranks every crate again, with its latest version; the ratchet then requires the
new list's top N, so it can fail on a crate that entered it.

## Native proc-macro coverage

Run `survey.py native --top 300 --work /tmp/zust-native` on x86-64 Linux. Every rank must build.
The command passes `--proc-macro-compiler zustc` to checks and builds, including the host workers
for Wasm targets. A skipped probe fails the run. The normal survey and its published results stay unchanged.
The same Wasm consumers run here. Other platform-specific libraries are built as dependencies on Linux
with their default features. Some have little or no code on this host. This does not test Windows or Apple
linking or execution. Build scripts keep their normal compiler selection by default.

Use `survey.py native --top 300 --zustc-scripts --work /tmp/zust-native-scripts` to require
`--build-script-compiler zustc` too, including builds of proc-macro consumers. Use a fresh
`ZUST_STORE` to measure this without artifacts from previous runs. Cargo still resolves metadata.
Inspect each package's `check.log` and `build.log` under the work directory's `probes` directory.

## Crate support ratchet

`passing.txt` is the ratchet. Its `top N` line is the **required tier**: every crate the survey measures among the
top N of `crates.tsv` must build, all of them. Its other lines are crate profiles that must build too: the tier's,
and extra.tsv's once they have built. A profile is a crate name and its requested features, including whether default
features are disabled. The ranks after N are measured only: they are in the report and on the dashboard, and a
failure there fails nothing.

The tier grows a step at a time. A successful survey on main raises N by 100 ranks (to the next multiple of 100, and
to the end of the list at most) while every measured crate of the next 100 ranks builds, and adds their profiles. So
when ranks 301 to 400 all build, the next survey on main makes the top 400 required, and from then on a pull request
that breaks one of them fails. N never goes down, and neither does the list. A pull request may raise `top N` itself;
its check then builds the new tier. *Measured* excludes the proc-macro crates without a consumer probe, the crates
for other targets and the programs (no library target); a step of the ranks with only those is no obstacle.

The **Crate support ratchet** PR check runs fresh check and build probes for every profile in `passing.txt` and every
profile of the required tier. The current survey list and lockfile supply the crate versions. Any protected profile
that fails or disappears fails the job, and so does any measured crate of the tier that does not build. Removing
entries from the base branch's baseline, or lowering its `top N`, also fails it. The `main` ruleset requires the
**Crate support ratchet** check from GitHub Actions and requires the PR branch to be up to date before merging. The
ratchet also runs a consumer of `async-trait`, `strum_macros`, and `time-macros`, with boxed patterns and
punctuated tokens in Syn and repetition over map values in Quote. It uses the survey versions
and requires zustc to compile the three proc-macro workers. The catalog's default `js-sys`, `wasm-bindgen`,
and `wit-bindgen` probes build for `wasm32-unknown-unknown` and use rustc for host procedural
macros. Node runs the guest's exported allocator. It checks UTF-8 strings in both directions across a host import,
a list of 32-bit integers, a tuple containing a number and a string, and the lifetime of an
exported resource.

The full survey on main fails its **Crate support on main** check on the same regressions. Its results are
available as a workflow artifact. Successful surveys publish the current results, add the newly passing profiles of
the tier and of extra.tsv to `passing.txt`, and raise the tier as above. Publication checks that the measured inputs
still match main, keeps every earlier entry, and checks that the new baseline is exactly what `ratchet.py tighten`
makes of the old one and the results. Other generated reports receive the same required status after verifying
that they only modify generated files.

## What a probe is

For a Linux crate `x` of version `v` with features `f`, `run` writes `<work>/probes/x/` (by default
`$TMPDIR/zust-crate-survey`):

```toml
[package]
name = "probe-x"
version = "0.0.0"
edition = "2021"

[lib]
path = "lib.rs"          # empty

[dependencies]
x = { version = "=v", features = [f] }

[workspace]
```

with a copy of its lock, `Cargo.lock` or `Cargo-2.lock` (cargo drops the packages the probe does not use and keeps the versions). Then, for
x86_64 Linux:

1. `cargo metadata`: the graph. zustc compiles the packages reached by normal dependencies, not through a proc macro.
2. `zago check`: each package's errors. A package's errors do not stop the check of the others, so the count is per
   package. It is a lower bound: zustc stops reading a crate at a syntax or macro error, and checks each function
   only up to its first error.
3. `zago build`, when the check found nothing: the crate and its dependencies compiled and linked.
4. With `--tests`, for the crates that build: the package's own tests (lib, bins, `tests/`; not doc tests), copied
   from the crates.io package to `<work>/tests/x/`, under `cargo test` and `zago test`, compared test by test.

For `js-sys`, `wasm-bindgen`, and `wit-bindgen`, the survey builds a small consumer for
`wasm32-unknown-unknown` and includes that target in the report. The `wit-bindgen` probe also runs the Wasm guest
with Node.js.

The Linux probes exercise `r-efi` GUID fields, `wasm-bindgen-shared` export names, and the
`windows-link` Unix macro expansion on `x86_64-unknown-linux-gnu`. The `redox_syscall` default-feature probe
builds on this target and calls its memory-mapped I/O API against a word in ordinary memory. The same target checks
`windows-result` HRESULT predicates and `windows-strings` Unicode conversion.

Each fixture in `native_macro_probes/` is a Linux executable for the default profile of the crate named by
the file. The proc macro and any companion dependencies use the catalog versions. zago requires a native
zustc worker to build the consumer. The probe then runs the executable and checks its behavior.

The target directory is deleted after each probe. Logs for the completed steps stay in the probe directory.

## Statuses

The first that applies:

| status | meaning |
|---|---|
| panic | zago or zustc panicked (exit 101) with no error reported: a compiler bug. The panic's message is the crate's error, counted in "Errors by kind" (mizchi/zust#345) |
| graph-fail | zago cannot plan the graph (two versions of one crate, mizchi/zust#28, and others) |
| errors | zustc reports errors in the crate's own code |
| blocked | the crate's own code checks, or is not read, and a dependency's does not |
| build-fail | the build fails during macro expansion, compilation, or linking |
| runtime-fail | the build succeeds and the probe fails its runtime check |
| builds | zago builds the crate and every dependency, and any runtime check passes |
| timeout / fetch-fail | over 900 s / cargo could not resolve or fetch it |

The support count includes crates with a probe for Linux or Wasm. The proc-macro crates without a consumer probe, the
crates for other targets, the programs (a crate without a library target, which cargo ignores as a dependency) and the
crates rustc does not build on x86_64 Linux either are listed as `skipped` and not counted. The last are marked by hand:
the kind `unbuildable` in crates.tsv, which `list` keeps for that version (bincode 3.0.0, a release that is only a
`compile_error!`). A crate that only builds with some feature gets it in extra.tsv, with `top`.

## Categories

Crates of one kind tend to stop zustc in the same places, so each crate has a category: from its crates.io categories
(`SLUGS` in survey.py), or by name where those say little (`BY_NAME`). `list` keeps the category a crate already has
in crates.tsv, so a category corrected by hand stays.

## What to fix, by importance

Every error (and every reason zago cannot plan or build a crate) is given the fix it needs:

1. The first row of `issues.tsv` whose regex matches the error's text, which gives its issue. A row whose issue is closed, `(N)`, still names the fix, but the fix has no open issue: the report shows it as "— (closed #N)".
2. Otherwise, a name zustc cannot find:
   - if the crate does not define it, a prelude addition (#250, closed);
   - if it does, one of the crate's own items zustc lost (#254, closed).
3. Otherwise, the error's text without places and names (its *kind*), with no issue yet.

Each surveyed crate that does not build needs the fixes of every error in its graph, its own and its dependencies'. Its downloads are shared equally among them. A fix's score, *holds back*, is the sum of its shares, as a share of the surveyed crates' downloads.

- **A sole blocker** of many popular crates ranks first.
- **A fix that is one of many** in each graph ranks lower.
- **A frequent error in crates nobody depends on** ranks low too.

*Alone* lists the crates that need only that fix. Fixing it makes them check, or plan, or build, until the next error shows.

The top rows without an open issue are the next ones to file, or, for a closed one, to reopen. When one is filed, add its row to `issues.tsv` (or write its number in the row); when it closes, write the number as `(N)`.

## Growing the tier: what the next one needs

The report's *By rank* table counts, for each tier after the required one, what it takes to make it required: the
measured crates of the top N that do not build, and the packages with errors in their graphs (or the crates zago
cannot plan or build). Under it, *The next tier, in the order to fix it* lists the next tier's crates one at a time.
Each step takes the crate with the fewest packages left to fix. Ties go first to the crate whose packages the most
other crates need, then to the fewest errors, then to rank. The step's *fix* column lists the packages the earlier
steps have not fixed, and *builds then* counts the crates that build after it. TODO.md has the order in one line, and
the dashboard has the table (`next_tier`, `next_tier_steps` and `to_raise` in results.json). Each step is a lower bound like every count
here: a fixed package can show its next error.

## Dependencies

Fixing a package low in many graphs helps every crate above it, but only the crates with nothing else left to fix
build. For each package with errors that holds back surveyed crates other than its own, the *Dependencies* table
gives:

- *under it*: the packages with errors below it. They come from the lock files' graph, every layer's, and are kept
  only when every crate that needs the package needs them too. A lock holds every feature's dependencies, so this
  keeps out an optional dependency that only another graph enables. Fix the packages under it first.
- *holds back*: the surveyed crates whose graph has it, not counting its own crate.
- *builds with what is under it*: the surveyed crates that build once it and the packages under it check.

The section also splits the crates that do not build into those with errors in their own code only, in their
dependencies only, and in both. In results.json this is `dependencies`.

## Packages with errors

For each package with errors:

- *needed by*: the surveyed crates (with errors, or blocked) whose graph has it;
- *alone*: those of them in which no other package has errors, so that fixing this package alone makes them check.

The list is ordered by the downloads of the *alone* crates, then by *needed by*. *Errors by kind* groups the errors by
their text without places, names and numbers: a kind in many packages is one gap of zustc's.

## How it relates to the rest of cratebench

- [`../popular/`](../popular/README.md): fewer crates, deeper. A program that uses each crate's API, run, with its
  output compared to rustc's.
- [`../test.py`](../README.md): the vendored crates' own tests. `run --tests` does the same for every crate that builds,
  from crates.io's packages, with no submodule.
