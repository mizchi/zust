# cratebench/survey: the top crates of crates.io

Which of crates.io's most used crates zustc builds, the errors left in each, and which packages to fix first. The
results are in [CRATES_SUPPORT.md](../../CRATES_SUPPORT.md) and on the [dashboard](https://mizchi.github.io/zust/crates/).

Nothing is vendored: the sources come from crates.io, and each probe is laid out in a temporary directory.

```bash
cargo build --release -p zustc -p zago
python3 cratebench/survey/survey.py run                 # every crate of crates.tsv (about an hour on 4 cores)
python3 cratebench/survey/survey.py run tokio serde     # some of them (the others' results are kept)
python3 cratebench/survey/survey.py run --tests         # also the own tests of the crates that build
python3 cratebench/survey/survey.py report              # CRATES_SUPPORT.md again from results.json
python3 cratebench/survey/survey.py verify              # CI ratchet for known buildable profiles
```

## Files

| file | what | written by |
|---|---|---|
| `crates.tsv` | the crates: the top N by recent downloads, then `extra.tsv`'s; rank, name, version, downloads, kind, category, features | `survey.py list [--top N]` |
| `extra.tsv` | extra crates and feature profiles, including profiles applied to an existing top-N row | by hand |
| `issues.tsv` | the fixes with a tracking issue: a regex on an error's text, the issue (`N` while open, `(N)` once closed), the fix's name | by hand, when an issue is filed or closed |
| `Cargo.lock` | one lock for every probe (the probes resolved as one workspace); each probe takes the versions it uses | `survey.py lock [--fresh]` |
| `results.json` | each crate's result, each package's errors, and the priorities and error kinds derived from them | `survey.py run` / `report` |
| `history.tsv` | one row per survey on main | `run --history` (CI) |
| `passing.txt` | the crate profiles that must pass on their survey target | the main-branch survey |

`list` and `lock` change what is measured, so run them on purpose and commit what they write: a new list or new
versions move the numbers as much as zustc does.

## Crate support ratchet

The **Crate support ratchet** PR check runs fresh check and build probes for every profile in
`passing.txt`. A profile is a crate name and its requested features, including whether default
features are disabled. The current survey list and lockfile supply the crate versions. Any protected
profile that fails or disappears fails the job. Removing entries from the base branch's baseline
also fails it. The `main` ruleset requires the **Crate support ratchet** check from GitHub Actions
and requires the PR branch to be up to date before merging. The ratchet also runs a
consumer of `async-trait`, `strum_macros`, and `time-macros`, with boxed patterns and
punctuated tokens in Syn and repetition over map values in Quote. It uses the survey versions
and requires zustc to compile the three proc-macro workers. The catalog's default `js-sys`, `wasm-bindgen`,
and `wit-bindgen` probes build for `wasm32-unknown-unknown` and use rustc for host procedural
macros. Node runs the guest's exported allocator. It checks UTF-8 strings in both directions across a host import,
a list of 32-bit integers, a tuple containing a number and a string, and the lifetime of an
exported resource.

The full survey on main fails its **Crate support on main** check on regressions. Its results are
available as a workflow artifact. Successful surveys publish the current results and add every newly
passing profile to `passing.txt`. Publication checks that the measured inputs still match main and
keeps every earlier entry. Other generated reports receive the same required status after verifying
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

with a copy of `Cargo.lock` (cargo drops the packages the probe does not use and keeps the versions). Then, for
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

The support count includes crates with a probe for Linux or Wasm.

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
