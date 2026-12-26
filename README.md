# zust

[![CI](https://github.com/mizchi/zust/actions/workflows/ci.yml/badge.svg)](https://github.com/mizchi/zust/actions/workflows/ci.yml)
[![Benchmark](https://github.com/mizchi/zust/actions/workflows/bench.yml/badge.svg)](https://mizchi.github.io/zust/benchmarks/)

**zustc** is a compiler for a subset of Rust built for fast incremental builds. **zust-analyzer** is a lightweight LSP server.

- **zustc** has its own front end: lexer, parser and type inference. It generates code with Cranelift (the default) or
  minclif, its own small x86-64 backend. It is tuned for the edit-one-thing-and-rebuild loop of development, and tries
  to minimize:
  - rebuild time
  - peak memory
  - disk used by the cache
  - output binary size

  zustc can compile itself.
- **zust-analyzer** is an LSP server for editors. It answers definition, references, hover, completion, rename and more
  with a light analysis over the token stream and a table of definitions. It works on ordinary Rust workspaces, and
  also indexes std and dependency crates.

> **Status**: experimental.
>
> - zustc does not support all of Rust ([supported language](docs/language.md)).
> - Built by Cargo, zustc writes x86-64 Linux executables with Cranelift (the default) or minclif. With Cranelift it
>   also writes for two more targets, both experimental:
>   - `--target wasm32-unknown-unknown`: a wasm module ([tests/wasm/README.md](tests/wasm/README.md))
>   - `--target aarch64-unknown-linux-gnu`: AArch64 Linux executables, linked by `aarch64-linux-gnu-gcc`
>     (`tests/compare_aarch64.sh` runs the example programs under qemu)
>
>   The zustc that zustc builds from its own sources has only minclif, so it writes x86-64 Linux only.
> - Security regression tests from past Rust CVEs and soundness bugs: [tests/security/README.md](tests/security/README.md).
>   What zustc does not catch yet, and what else is left: [TODO.md](TODO.md).
> - zustc's checks (types, borrow checking, region errors against signatures) are partial, so it is not a replacement for rustc for checking correctness.
> - zust-analyzer implements only part of what rust-analyzer does.

## Requirements

- A Linux x86-64 host to build and run zustc, zust-analyzer and zago: CI runs on it, and other hosts are not tested
  (what zustc can write for is under Status, above)
- A Rust toolchain that supports edition 2024 (rustup stable is fine)
- The C compiler driver `cc` (used to build the link line)
- A linker. zustc tries wild, mold, rustup's rust-lld, ld.lld and ld in that order. On WSL, automatic selection tries wild and mold outside Windows drive mounts and then rust-lld before searching the full PATH. Use `--linker` to select a specific linker anywhere on PATH.
- For zust-analyzer to resolve std definitions, rust-src: `rustup component add rust-src`

## Install

```bash
git clone https://github.com/mizchi/zust.git
```

```bash
cd zust
```

```bash
cargo install --path .
```

```bash
cargo install --path crates/analyzer
```

```bash
cargo install --path crates/zago
```

This puts `zustc`, `zust-analyzer` and `zago` in `~/.cargo/bin`. You can also run `cargo build --release --workspace` and use
the binaries in `target/release/` without installing.

## Using zustc

### A single-file program

```bash
zustc hello.rs -o hello
```

```bash
./hello
```

- **Output path:** without `-o`, the output goes next to the input with the extension removed (`hello`).
- **Files next to the output:**
  - `hello.cache`: the cache
  - `hello.link`: the saved link line
  - `hello.stamp`: the stat stamps of what the build read (a no-op build stops there)
- **The object file** `hello.o` is written for the linker and removed after it: the cache keeps its hash, which is all
  the next build needs. `--keep-obj` keeps it.
- **Rebuilds:** only the functions that changed are recompiled. If nothing changed, zustc does not even link.

`mod x;` reads `x.rs` or `x/mod.rs`.

### Check only

```bash
zustc check hello.rs
```

This runs up to type checking (no code generation) and prints all diagnostics. It also checks unreachable functions
and every requested instance of generic functions. When a round of the check has at least 32 functions per worker to
check, they are split across at most `-j N` forked processes (N is the number of CPUs by default); the diagnostics are
the same at any `-j`.

### Multiple crates

Pass a file that lists one crate per line. Each line is `lib|bin <name> <root file> [dependencies..]`, with paths
relative to that file:

```text
lib util util/src/lib.rs
lib geom geom/src/lib.rs util
bin app app/src/main.rs geom util
```

```bash
zustc build workspace.txt -o target
```

- Words after the dependencies set more of the crate:
  - `features=a,b`: its features;
  - `cfg=name` / `cfg=name=value`: other cfgs (what a build script's `rustc-cfg` gives);
  - `env=KEY=VALUE`: the values `env!` / `option_env!` see (`CARGO_PKG_*`, `OUT_DIR`);
  - `exe=NAME`: a bin's executable name;
  - `extern=ALIAS=NAME`: the dependency NAME under the name ALIAS in this crate (a renamed dependency, rustc's
    `--extern ALIAS=..`). Every module of the crate sees it; NAME keeps its own name everywhere else.

  In a value, `%`, `#` and white space are written `%XX`. A name `env!` does not find there is looked up in zustc's
  own environment, as rustc does.
- Each crate gets its own object file and cache, and they are linked at the end. With
  `--target wasm32-unknown-unknown`, the crates' functions and data are put into one wasm module per bin.
- Changing the body of a function in a crate that others depend on does not recompile the dependents; zustc only
  relinks.
- See `tests/workspace/` for an example.
- zustc does not read Cargo.toml: zago (next section) does.

### Cargo packages (zago)

`zago` builds a Cargo package with zustc: it reads Cargo.toml and Cargo.lock, takes crates.io sources from
`$CARGO_HOME/registry/src` (where `cargo fetch` puts them), turns on features as cargo does, and builds the graph as a
zustc workspace ([docs/zago.md](docs/zago.md)).

On the first build, run, check or test, zago calls Cargo on your PATH if it needs to create Cargo.lock
or fetch missing dependencies. Use `--locked` to keep the lock unchanged, `--offline` to use only cached
packages, or `--frozen` for both.

```bash
zago run
```

- Commands: `build`, `run`, `check`, `test`, `metadata` (the JSON of `cargo metadata`), `clean`, with cargo's flags
  for them. `zago check` checks every crate a build compiles and lists each one's errors, writing no objects.
  `zago test` runs each test in a process of its own, all at once, as cargo-nextest does.
- Output goes to `target/zust/<profile>/`. With `--target wasm32-unknown-unknown`, each bin is a wasm module in
  `target/zust/wasm32-unknown-unknown/<profile>/`, and `zago run` runs it with
  `CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUNNER`, as cargo does.
- Build scripts run as under cargo (compiled by zustc, or by rustc when zustc cannot), and their cfgs, `rustc-env` and
  `OUT_DIR` reach the crates. A proc-macro dependency is built by rustc and run by the toolchain's proc-macro server
  (`rust-analyzer-proc-macro-srv`): its attributes, derives and function-like macros expand (mizchi/zust#29).
- A renamed dependency (`common = { package = "crypto-common" }`) is the library under that name in its dependent
  only, as rustc's `--extern common=..`.
- Not yet: two versions of one crate, git dependencies, its own resolver (mizchi/zust#28).

### Options

| option | meaning |
|---|---|
| `-o PATH` | output path (the output directory for `build`) |
| `-O` | optimize: inline small functions and use Cranelift's `speed` level. Disables overflow checks |
| `--backend=cranelift\|minclif` | code generator (default cranelift; also `ZUSTC_BACKEND`) |
| `--linker=wild\|mold\|lld\|bfd\|PATH` | choose the linker |
| `--features=a,b` | enable `#[cfg(feature = "..")]` |
| `--cfg NAME` / `--cfg NAME="V"` | set a cfg, as rustc's `--cfg` |
| `--test` | build the `#[test]` functions with a harness: `--list`, and one test per process (see [docs/zago.md](docs/zago.md#tests)) |
| `-j N` | at most N worker processes: for code generation, and for `check` (default: the number of CPUs) |
| `--time` | print the time of each phase and the peak RSS |
| `--no-cache` | neither read nor write the cache |
| `--keep-obj` | keep the object file `<output>.o` after linking |

Panics are reported in the same form as rustc: `thread 'main' panicked at src/main.rs:LINE:COL:`, then the message,
then exit code 101. Integer overflow is checked as in a rustc debug build; `-O` turns the checks off.

## Using zust-analyzer

zust-analyzer is an LSP server over stdio; start `zust-analyzer` from your editor's LSP client. It treats the
directory with Cargo.toml as the workspace root and indexes:

- the crates: lib, bin, tests, examples and build.rs, plus the files reachable through `mod`
- std, from rust-src
- the dependencies listed in Cargo.toml, using the versions from Cargo.lock, that are present under
  `~/.cargo/registry/src`

### Neovim (0.11 or later)

```lua
vim.lsp.config('zust_analyzer', {
  cmd = { 'zust-analyzer' },
  filetypes = { 'rust' },
  root_markers = { 'Cargo.toml', '.git' },
})
vim.lsp.enable('zust_analyzer')
```

### Helix (`languages.toml`)

```toml
[language-server.zust-analyzer]
command = "zust-analyzer"

[[language]]
name = "rust"
language-servers = ["zust-analyzer"]
```

Any other editor works too, as long as its client can start an arbitrary command as an LSP server.

### Features

| feature | supported |
|---|---|
| documentSymbol / workspace/symbol | yes |
| definition / references / documentHighlight | yes |
| hover / completion / signatureHelp | yes |
| rename / prepareRename | yes (edits only files inside the workspace) |
| publishDiagnostics | yes (zustc's check of the document's crate, [below](#diagnostics); code zustc cannot handle may get false diagnostics) |
| semanticTokens / inlayHint / codeAction / formatting | no |

Documents are synced incrementally: didChange receives the ranges an edit changed (or the whole text, if the client sends it).

### Diagnostics

In a Cargo workspace, a document is checked with its crate, as `zago check` checks it: its modules, its dependencies
(as interfaces) and the other open documents, unsaved text included. The workspace is planned once, in the background
(features, build scripts and proc macros as a build has them); each edit then checks only the crates that read the
changed file, and their unchanged functions are not checked again.

- A library's and a binary's code is checked with `cfg(test)` on, so a `#[cfg(test)] mod tests` gets diagnostics too.
- Only the workspace's own files get diagnostics. A dependency's own errors are zustc's limits, not your code's, and
  are not shown.
- A document is checked alone (as one file, as before) when there is no Cargo.toml at the root, when the plan fails
  (no Cargo.lock, two versions of one crate: the reason is written to stderr), or when no crate of the workspace reads
  the file.

### Types in hover

Hover on a use of a local and `zustc/typeAt` show the type zustc's check gave the expression: `v: u64` for
`let v = s.parse().unwrap(); let n: u64 = v;`, where reading the tokens cannot tell. This works in a document checked
with its crate and in one checked alone. A generic function's types are in its parameters' names (`t: &T`), for the
functions of the open documents (in a workspace, the other files' generic functions are not checked for them). Until the
check of a change answers, and wherever the check has no type (a binding's own place, a function the check could not
go through), hover guesses the type from the tokens, as before.

### Configuration (environment variables)

| variable | meaning |
|---|---|
| `ZUST_ANALYZER_MEM_MB` | how much workspace file text to keep in memory, in MB (default 4). Files beyond it are reread when needed |
| `ZUST_ANALYZER_NO_STD` | do not index std |
| `ZUST_ANALYZER_NO_DEPS` | do not index dependency crates |
| `ZUST_ANALYZER_NO_CRATES` | check each document alone, not with its crate |
| `ZUST_ANALYZER_SYSROOT` | sysroot to look for the std sources in (default: `rustc --print sysroot`) |

Known differences from rust-analyzer are listed in [CONTRIBUTING.md](CONTRIBUTING.md#zust-analyzer-remaining-differences-from-rust-analyzer).

## Status

Numbers measured <!-- measured -->2026-12-26, fd75215<!-- /measured --> by CI on each push to main. Details:
[SUPPORT.md](SUPPORT.md) (what is supported) and [PERFORMANCE.md](PERFORMANCE.md) (speed, size, memory, and
comparisons with rustc and others).

### Coverage of rustc's test suite

zustc run against rustc's own UI tests (`tests/ui` of rust-lang/rust 1.100.0, `python3 bench/rust_ui.py`), counting
only the tests it can be asked to handle (no nightly features, auxiliary crates that are proc macros or have nightly
features, or special flags):

<!-- auto:ui -->
| kind | applicable | pass |
|---|---:|---:|
| run-pass (builds, runs, same output) | 2622 | 2622 (100.0%) |
| check-pass (accepted by `zustc check`) | 1880 | 1879 (99.9%) |
| build-pass | 152 | 152 (100.0%) |
| compile-fail (rejected at an annotated line) | 7623 | 7615 (99.9%) |
<!-- /auto:ui -->

[SUPPORT.md](SUPPORT.md) breaks this down by area: the language, the checks, the runtime and std, and what is left.

### Crates from crates.io

CI builds crates.io's 1000 most-downloaded crates with `zago` after each push to main (the crate survey). The top
ranks are a required tier: all of them must keep building, and a pull request that breaks one fails its checks. The
tier grows by 100 ranks whenever the next 100 all build; the ranks after it are measured only.
[CRATES_SUPPORT.md](CRATES_SUPPORT.md) has the count of those that build, by rank and in all, each failing crate's
first errors and the fixes ranked by the downloads they hold back; the
[crate dashboard](https://mizchi.github.io/zust/crates/) shows the same over time. [TODO.md](TODO.md#crate-coverage-what-to-fix-next) keeps the order of work, and where serde, tokio,
anyhow, syn and regex stand.

### Speed

CI measures each push to main:

- builds, instruction counts, memory and sizes on generated programs
- the run time of small programs built with `-O`
- zust-analyzer's latency, and how often its answers match rust-analyzer's
- rustc's tests/ui

Each number over time is on the [benchmarks page](https://mizchi.github.io/zust/benchmarks/).

The [comparison](https://mizchi.github.io/zust/compare/) times the same builds and edits with rustc, blaze and forge,
one pattern at a time, on libraries, real-world apps and generated code. It includes the patterns where zust is
slower. [PERFORMANCE.md](PERFORMANCE.md) has the tables and how each was measured.

## Roadmap

What is planned and what blocks it: [CONTRIBUTING.md](CONTRIBUTING.md#roadmap) and the
[issues](https://github.com/mizchi/zust/issues).

## Documentation

- [docs/language.md](docs/language.md): the subset of Rust that zustc supports, and what it does not
- [docs/architecture.md](docs/architecture.md): crate layout, the pipeline, how incremental builds work, value representation
- [docs/reports/](docs/reports/README.md): work log, as dated reports (benchmark results and what was done at each step)
- [SUPPORT.md](SUPPORT.md): what is supported, by area, with rustc's tests/ui pass rates
- [CRATES_SUPPORT.md](CRATES_SUPPORT.md): the crate survey (which of crates.io's top crates build, and what stops the rest)
- [TODO.md](TODO.md): what is known to be left
- [PERFORMANCE.md](PERFORMANCE.md): the KPIs, and comparisons with rustc, relax, blaze and rust-analyzer
- [CONTRIBUTING.md](CONTRIBUTING.md): how to develop (setting up a clone, tests, KPIs, benchmarks, reports) and the roadmap
- On [mizchi.github.io/zust](https://mizchi.github.io/zust/): the [playground](https://mizchi.github.io/zust/playground/)
  (zustc in the browser), the [crate dashboard](https://mizchi.github.io/zust/crates/), the
  [development dashboard](https://mizchi.github.io/zust/dashboard/) (commits, pass rates and KPIs over time), the
  [comparison with rustc, forge and blaze](https://mizchi.github.io/zust/compare/) (build times of the edit loop) and the
  [benchmark history](https://mizchi.github.io/zust/benchmarks/)

## License

Like Rust itself, zust is dual-licensed; you may use it under either of:

- Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE))
- MIT license ([LICENSE-MIT](LICENSE-MIT))

at your option.

Unless you explicitly state otherwise, any contribution intentionally submitted for inclusion in this repository, as
defined in the Apache-2.0 license, shall be dual licensed as above, without any additional terms or conditions.

The crates in `cratebench/vendor/` (git submodules used by the benchmarks) are under their own upstream licenses.
