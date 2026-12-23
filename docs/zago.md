# zago: Cargo packages with zustc

`zago` builds a Cargo package with zustc, as `cargo build` builds it with rustc. It reads Cargo.toml and Cargo.lock,
finds the sources, turns on features as cargo does, and gives the graph to zustc's workspace build in the same
process. `zago metadata` writes the JSON of `cargo metadata`. The plan and what is left: mizchi/zust#28.

```bash
cargo install --path crates/zago
```

```bash
zago run
```

## Commands

| command | what it does |
|---|---|
| `zago build` | builds the package of the manifest (every member, for a virtual workspace) and its dependencies |
| `zago check` | checks every crate a build compiles and lists each one's errors (below); writes no objects |
| `zago run [-- args]` | builds, then runs the binary (`--bin` chooses one when there are several) |
| `zago test [filter] [-- args]` | builds the tests, then runs each one in a process of its own, all at once (below) |
| `zago metadata` | the package graph as `cargo metadata --format-version 1` writes it |
| `zago clean` | removes `target/zust` |

Options:
- `--manifest-path <Cargo.toml>`: the package. Without it, zago uses the nearest Cargo.toml from the current
  directory up.
- `-r` / `--release`: zustc's `-O`.
- `-F` / `--features a,b`, `--all-features`, `--no-default-features`. `dep/feat` names a dependency's feature.
- `--target <triple>`: `x86_64-unknown-linux-gnu` (the default) or `wasm32-unknown-unknown`.
  - For wasm32, each bin is one wasm module, `target/zust/wasm32-unknown-unknown/<profile>/<bin>.wasm`.
  - `zago run` runs it as cargo does: with the program in `CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUNNER`, split on
    white space, then the module and the arguments. In this repository the runner is `node tests/wasm/run.mjs`.
  - Build scripts are still built for the host and run on it.
- `-p` / `--package <name>` (also `<name>@<version>`, with a partial version such as `0.2` too, repeatable): the
  workspace members a command works on, in place of the default selection (below), with the features that they turn
  on, as cargo's `-p`. `zago test` takes the dev-dependencies of the selected members alone. `--workspace` (`--all`)
  selects every member. A name that only a dependency has is an error: zago builds members only.
- `--bin <name>`, `-j <n>`, `--time` (zustc's timings), `--no-cache`.
- `--build-script-compiler auto|zustc|rustc`: what compiles build scripts (below). `auto`, the default, tries zustc
  and falls back to rustc.
- `-v`: prints the workspace zago gives zustc, in the format of `zustc build`. It is also written to
  `target/zust/<profile>/zago-ws.txt`, so `zustc build` can repeat the build. A bin whose crate name differs from its
  executable's (a package's lib and bin share the package's name, so the bin's crate is `<name>-bin`) carries
  `exe=<name>`. Each crate's cfgs from its build script and its environment for `env!` (`CARGO_PKG_*`, `OUT_DIR`)
  are there too (`cfg=`, `env=`), and its renamed dependencies (`extern=common=crypto_common`).
- `--filter-platform <triple>` (metadata).
- `--locked` requires an up-to-date Cargo.lock. `--offline` restricts Cargo to its local cache.
  `--frozen` combines the two flags.

Output goes to `target/zust/[<triple>/]<profile>/` (`CARGO_TARGET_DIR` moves `target`), apart from cargo's own
output. A binary is `target/zust/debug/<name>`.

## What it reads

- **Manifests.**
  - `[package]`, with the fields a workspace member inherits (`version.workspace = true` ...).
  - `[lib]` and `[[bin]]`, and the targets Cargo finds by itself: `src/lib.rs` (unless `autolib = false`),
    `src/main.rs`, `src/bin/*.rs`, `src/bin/*/main.rs` (unless `autobins = false`).
  - A bin's `required-features`: a default build leaves the bin out while they are off, and asking for it by name
    says which are missing. `default-run` chooses the bin of `zago run`.
  - Dependencies of the three kinds, also under `[target.'cfg(..)']`, with renames, `optional`,
    `default-features` and `features`.
  - `[features]`, and `[workspace]`:
    - members with `*` globs, each directory once;
    - path dependencies inside the workspace's directory, which are members without being listed, as in cargo;
    - `exclude`, `default-members`, `[workspace.dependencies]`;
    - a member's inherited fields also when its own Cargo.toml is given (`--manifest-path`);
    - which packages a command works on: a member's own manifest selects that member; the workspace's root
      manifest selects `default-members` (globs too), else the root package, else every member. `--features` and
      `default-run` apply to that selection.
  - The TOML parser is zago's own (`crates/zago/src/toml.rs`).
- **Cargo.lock** (versions 1 to 4). On the first `build`, `run`, `check` or `test`, zago looks for Cargo on PATH
  and runs `cargo generate-lockfile` if the lock is missing. A dependency just added to a member's (or a path package's) manifest that
  the lock lists no edge for takes the newest package of the lock that fits it, as cargo does offline, and zago
  writes the edge into Cargo.lock as cargo would (unless `--locked`). When a required dependency or member is missing
  from the lock, zago runs `cargo fetch` to update it while preserving compatible versions.
- **Sources.**
  - Workspace members and path dependencies.
  - crates.io packages in `$CARGO_HOME/registry/src`, where `cargo fetch` puts them.
  - A package that is not downloaded (one for another platform) is read from cargo's index cache
    (`registry/index/*/.cache`): its dependencies and features, enough for `metadata`. When a build needs its sources, zago runs
    `cargo fetch` and reloads the graph. It reports each Cargo command on stderr. If Cargo is unavailable,
    the diagnostic explains which command to run.

## Features, as cargo turns them on

- **`zago build`** uses the rules of cargo's feature resolver (resolver 2 and 3). It is used for builds:
  - a package built for the host (a build dependency, a proc macro and what they use) has its own feature set;
  - dev-dependencies are left out;
  - a `[target.'cfg(..)']` dependency is checked against the side it is on;
  - a weak `dep?/feat` waits until something else turns `dep` on.
- **`zago metadata`** gives what `cargo metadata` reports, which comes from cargo's dependency resolver:
  - one feature set per package, over every kind and every platform;
  - a weak `dep?/feat` also pulls `dep` into the graph;
  - `--filter-platform` only chooses which edges are shown. An edge is shown if one of its declarations applies,
    and its `dep_kinds` list all its declarations.
- **In both:**
  - `x/f` turns on dependency `x`, and, when `x` is optional, the feature named `x` if there is one;
  - an optional dependency that no feature names with `dep:` has an implicit feature of its name.

`crates/zago/tests/zago.rs` checks that `zago metadata` and `cargo metadata` give the same graph for the test
packages and for cratebench/ui's dioxus and leptos apps (344 and 180 packages; also with `--filter-platform` for
wasm32 and x86-64 Linux). For dioxus, zago takes 39 ms and cargo 320 ms.

## Build scripts

A package's `build.rs` runs before its crates are built, as under cargo:

- **Compiling it.** It is a binary for the host, with the package's build-dependencies.
  - `auto` (the default): zustc builds the build-dependencies and the script as one zustc workspace. When zustc
    cannot (a std function it lacks, a proc-macro build-dependency), rustc builds them instead: the build-dependencies
    as rlibs (a proc macro as a dylib), then the script.
  - `-v` says which compiler built a script, and why zustc could not. zago remembers the choice until the sources
    change.
- **Running it.** It runs in the package's directory, with the variables cargo sets:
  - `OUT_DIR`, `TARGET`, `HOST`, `NUM_JOBS`, `OPT_LEVEL`, `DEBUG`, `PROFILE`;
  - `CARGO_MANIFEST_DIR`, `CARGO_MANIFEST_PATH`, `CARGO_MANIFEST_LINKS`, `CARGO_PKG_*`;
  - `CARGO_FEATURE_<NAME>` and `CARGO_CFG_<KEY>` (rustc's values for the target);
  - `RUSTC`, `RUSTDOC`, `CARGO`, `CARGO_ENCODED_RUSTFLAGS`;
  - `DEP_<LINKS>_<KEY>` from the `links` packages it depends on.

  `RUSTC` is the real rustc, so a script's probes and version checks see what they see under cargo.
- **Its output**, in the `cargo:` and `cargo::` forms:
  - `rustc-cfg` and `rustc-env` go to the package's crates;
  - `warning` is printed, and `error` stops the build;
  - `metadata` (and, in the old form, any other key) goes to the dependents' scripts as `DEP_<LINKS>_<KEY>`;
  - Native builds apply plain, `static=` and `dylib=` library names from `rustc-link-lib`. Zago looks for libraries in
    `rustc-link-search` directories before using the system linker search path. Other link directives produce a warning.
- **When it runs again.** Its output is kept in `target/zust/<profile>/build/<package>-<hash>/run`. It runs again when
  the script changes, when cargo's variables change, or when a file or variable that `rerun-if-changed` /
  `rerun-if-env-changed` names changes. A script that prints neither runs again when any file of its package
  changes, as cargo does.
  - A run is not kept when a file it depends on changed while it ran (also one removed: the directory's time says
    so), when a directory could not be read, or when a file it names does not exist (cargo runs such a script every
    time).
  - The old result is removed before a script runs again, so a run that fails leaves nothing to reuse.
  - Two zago processes that share a target directory take turns, as cargo does: a build holds a lock on it from
    its first build script to its last compiled crate, so the `OUT_DIR` a script filled is the one its crates read.
- **rustc's builds** of the host libraries and scripts are kept while the rustc (`rustc -vV`), the sources, the
  dependencies' artifacts and the files their build scripts wrote to `OUT_DIR` are the same.
  - A host library is named by a hash of what it is built from: its package, its features, what its dependencies
    were built from, what its build script gave, and the contents of its `OUT_DIR`. Nothing of the target directory
    goes in: a new target directory, or another project, gives a registry package the same name and rustc the same
    command. rustc is given `--remap-path-prefix=<target dir>=/zago-target`, so the library is the same file too
    (an `include!` of a file in `OUT_DIR` would otherwise put the target directory's path in it). So the store
    (below) and a compiler cache in front of rustc serve them. zago runs rustc as cargo does, through
    `RUSTC_WRAPPER` (and for the workspace's members `RUSTC_WORKSPACE_WRAPPER`): with
    `RUSTC_WRAPPER=kache` ([kache](https://github.com/kunobi-ninja/kache)) or `sccache`, a cold build of a project with serde
    (derive) and thiserror takes 3.1 s in place of 8.9 s
    ([the measurement](reports/2026-12-06-02-shared-store-design.md)).

Every crate also gets cargo's variables for `env!` / `option_env!`: `CARGO_PKG_*`, `CARGO_MANIFEST_DIR`,
`CARGO_CRATE_NAME`, and for a bin `CARGO_BIN_NAME`. `OUT_DIR` and the script's `rustc-env` come on top of those.

## Proc-macro dependencies

Linux x86-64 debug builds use [zustc workers](#zustc-proc-macro-workers) by default. With the toolchain server,
rustc builds a proc-macro dependency as a dylib, and its dependencies as
rlibs. Their build scripts run first, and the builds are kept as the build scripts' host libraries are. zustc gets the
crate as a stub library of its name with the dylib beside it (`pm=PATH` in the workspace file). The toolchain's
proc-macro server (`libexec/rust-analyzer-proc-macro-srv` in rustc's sysroot, from the `rustc` component) loads the
dylib and expands each use:
- **What is a use.** zustc finds a use by its name, as zago's check found them before:
  - an attribute macro: `#[wasm_bindgen]`, `#[wasm_bindgen_macro::wasm_bindgen(..)]`, or a name brought in by `use`
    (also renamed);
  - a derive: `#[derive(.., Describe)]`. A derive of the language's name counts only when the crate imports one of
    that name from outside std;
  - a function-like macro: `pm::html!(..)`, in item, statement or expression position. Its output is placed as a
    `macro_rules!` call's expansion is.
  - Only the proc-macro crates a crate reaches count: its dependencies, or what its libraries re-export. A path into
    std or a tool (`#[rustfmt::skip]`) is never a proc macro's.
  - **Which crate's.** A path is the macro of the crate it starts from: `pm::make!()`, or `re::make!()` when the
    library `re` re-exports it (its `pub use`s, renames and globs too). Such a path stays the proc macro's beside a
    `macro_rules! make`, and in `stringify!(..)` it is kept as written. A name brought in by `use` (also in a brace
    group) is the macro of the crate that `use` starts from. The `use`s are one table per crate, so two modules that
    import different crates' macros under one name are not told apart.
- **What a macro gets.**
  - The item as tokens, with its cfgs already evaluated and its doc comments as `#[doc = ".."]`.
  - The crate's compile-time environment (`CARGO_PKG_*`), with `CARGO_MANIFEST_DIR` as its current directory.
  - An attribute macro's item comes without that attribute. A derive's item comes without that `#[derive]`, and the
    item keeps its other derives.
- **Its output is read again**, so the macros it uses expand in turn, outermost first as rustc does. The arguments of
  a macro call are not read before the call expands.
- **Caching.** A local crate also keeps the previous expansion of each proc-macro invocation. If a source
  edit requires preprocessing again, unchanged calls can reuse their output and input-relative token locations.
  A change to the invocation text, attribute arguments, environment, macro build or preprocessing context
  invalidates the corresponding entries. Repeated calls with identical inputs keep separate entries in order.
  For macros that depend on external files or process state outside these inputs, use `--no-cache` to force
  fresh expansion.
- **Not yet.**
  - Proc-macro output lacks full hygiene. Toolchain server expansions use call-site locations. The native worker
    can preserve locations from input tokens as described below.
  - A proc macro among a build script's build-dependencies: rustc builds that script.

When the rustc path has no server (`ZUSTC_PROC_MACRO_SRV` set and empty, or a toolchain without it), a proc-macro dependency is a
stub library of its name only, so a crate that only re-exports it builds (`pub use thiserror_impl::*;`, serde's
`derive` feature). zustc would drop an unknown attribute silently, so using a proc macro is then an error before
anything is built:
- a crate of the build that uses one of the stub's derives (`#[derive(thiserror::Error)]`), or one of its attribute
  macros (`#[wasm_bindgen]`, also renamed: `use wasm_bindgen::prelude::wasm_bindgen as wb;`), is an error naming #29.
  - Each crate is read as zustc reads it: the files of its module tree, with its features and cfgs. So a use in a
    file it does not reach, under a cfg that is off, or in a `macro_rules!` body that is neither called nor exported
    does not count.
  - The proc-macro crate's root is read with its features, so `#[cfg_attr(feature = "x", proc_macro_attribute)]`
    counts when the feature is on;
- a function-like macro (`html!(..)`) expands to a `compile_error!` naming #29.

### zustc proc-macro workers

Linux x86-64 debug builds use zustc workers for proc-macro dependencies. If a worker fails to build, fails to start,
exits before replying, or sends an invalid reply, automatic mode can build that dependency with rustc and run it on
the toolchain's proc-macro server. The rest of the expansions from that worker use the same dylib for the build.
A worker's standalone `compile_error!` uses the input location assigned to its `compile_error` token when the macro
returns it with a span from the current invocation. Diagnostics without an input location and worker panics point to
the invocation. Release builds and other hosts use the toolchain server. Builds using `ZUST_STORE` also use the server
when it is available, so they can reuse cached host libraries
across projects. Use `--proc-macro-compiler rustc` to select it explicitly or `--proc-macro-compiler zustc` to require workers
on Linux x86-64.

zago builds each proc-macro package and its host libraries in a zustc workspace and starts its worker at the first
expansion. Host features, renamed dependencies, and build-script output use the normal resolver and runner.
`--build-script-compiler` chooses how to compile build scripts. Proc macros needed by host libraries also use workers.

With `ZUST_STORE` enabled, a native worker and its input stamp can be restored in a fresh target directory.
Use `--proc-macro-compiler zustc` to select this path when a toolchain server is installed. `--time` reports
`proc-macro worker NAME from the store` when the executable is restored. A worker that reads `OUT_DIR`
or runs another proc macro during its own compilation keeps its executable in its target directory.

The worker retains the byte ranges of input tokens and groups so macros can read their text with `Span::source_text`
and copy that location with `set_span` and `located_at`. An attribute macro receives its arguments and item
as separate streams. The worker returns source plus the input locations retained by the returned token trees.
A later proc-macro expansion diagnostic can follow those locations back across nested expansions.
Workspace checks and builds also use the retained positions when a compiler diagnostic points at a returned token.
The workspace's prepared expansion cache stores these positions for subsequent runs.
The worker uses `proc-macro2`'s compiler wrapper to carry token trees and their input locations through conversions
and into `quote_spanned!`. When a worker build with the wrapper fails, zago retries with the text bridge and still
builds the worker with zustc. That bridge recreates tokens from source text and loses their input locations.
Automatic mode skips this retry when the error is in a package other than `proc-macro2` and the toolchain server is
available: the text bridge does not change that package, so zago falls back to rustc at once.
`TokenStream::from_str` asks the host to tokenize the generated source and returns tokens with call-site spans.
Compatibility with the wrapper and hygiene contexts are tracked in [#1268](https://github.com/mizchi/zust/issues/1268).
The timings cover the host build, worker startup, transfer, macro execution and output conversion.

The worker test builds a derive with `proc-macro2` 1.0.107, `syn` 3.0.10, and `quote` 1.0.47.
The derive parses the input with `syn`, interpolates the parsed identifier with `quote!`, and returns the
generated code through the worker. With the toolchain server disabled, the app prints the same value as the
Cargo build. The test uses `--build-script-compiler zustc`, including for the `proc-macro2` build script, which
still queries rustc for its own capability probes. [Worker tests](../crates/zago/tests/zago.rs)

`displaydoc` 0.2.7 runs for a unit struct and a tuple struct that interpolates its field, independently and
together in one module. The test compares both macro backends with Cargo. Lowering retains the original scopes
of the generated helper traits for reference blanket impl lookup.

On Linux, `python3 bench/lsp_proc_macro.py --binary target/release/zust-analyzer` measures LSP completion
while a proc macro waits for a file and again after an edit. It also measures completion inside the locked
Dioxus and Leptos fixtures and reports when the analyzer falls back to checking the open document alone.

`thiserror-impl` 2.0.21 expands a unit struct, and tuple and named-field patterns in both structs and enums.
Their output matches Cargo with the toolchain server disabled. The real-world `errors` benchmark also runs in
that mode with the `thiserror-impl` worker and matches its expected output.
`serde_derive` 1.0.229 builds with zustc and runs 26 `Serialize` and 26 `Deserialize` expansions in the
real-world `derive` benchmark. With the toolchain proc-macro server disabled, the executable matches
the benchmark's expected output, including JSON round trips and rejection of invalid input.
`yoke-derive` 0.8.4 expands `Yokeable` for a struct with a borrowed field. The fixture matches Cargo with
the toolchain server disabled. The `icu_normalizer` 2.4.0 survey configuration also builds with the
`yoke-derive` worker selected and the toolchain server enabled for other macros such as `displaydoc`.

In the first experiment on 2026-12-07, the dependency-free `Describe` test fixture produced these median `zago build --offline --time -j 1`
wall times over five alternating runs per path in Colima's Linux x86-64 container on Apple Silicon (Rosetta).
Each cold run used a new target directory with the shared store disabled.

| Scenario | Toolchain server | zustc worker |
| --- | ---: | ---: |
| Empty target | 1,584 ms | 716 ms |
| No changes | 218 ms | 35 ms |
| Edit outside the derive input | 697 ms | 322 ms |
| Edit to a derive input | 653 ms | 333 ms |

At the time of that experiment the no-op run reused the worker and both edited runs expanded both derives.
The current [worker test](../crates/zago/tests/zago.rs) counts zero expansions for an edit to the caller,
one for changing just one derived struct, and two after a change to the macro implementation. These wall times include tool startup. In this environment
`rustc --print sysroot` alone took 114 ms (median of five).

The derive using `syn` and `quote` took the following wall times in the same environment, with the shared store
disabled and a new target directory for each cold run (median of three alternating runs per path).
The edited run changed only the caller of the generated method.

| Scenario | Toolchain server | zustc worker |
| --- | ---: | ---: |
| Empty target | 8,796 ms | 5,839 ms |
| No changes | 258 ms | 174 ms |
| Edit outside the derive input | 697 ms | 446 ms |

## Rebuilding a crate: dependency bodies left out

A crate's build reads its dependencies' interfaces whole, but compiles only the generic fns it calls. After each
build, zustc records in `<crate>.bodies` (next to the crate's object in the target directory) the dependency fns
whose bodies no compiled fn called or referenced. The next build of that crate replaces those bodies with the
invalid call `0u8()` before the text is prepared, so every stage reads less. On the realworld apps,
an edit to the app's `main.rs` with dependencies unchanged builds the app crate 20–24% faster (derive 1393 → 1116
ms, service 6114 → 4655 ms, async 2644 → 2085 ms; [measurements](https://github.com/mizchi/zust/issues/1287)).

- A body that is needed again makes the build fail. That happens when the edit calls a fn the crate did not call
  before, and the crate is then built again with every body. An error in the crate's own code is shown from the
  first build, without building again: the bodies left out are not compiled, so it is the error the build with every
  body gives. Any other error is the one of the build with every body. The miss costs the failed attempt, and the next build recompiles the fns whose keys changed (derive: about
  3 s more over the two builds).
- Kept whatever the record says: the bodies of `const fn`s, of fns returning `impl Trait` (also inside a type), and
  of the fns of forwarding impls (`impl .. for &T`, `&mut T`, `Box<T>`), which zust reads without compiling them.
  A body whose absence made a build fail without being compiled is kept from then on.
- A dependency's places count only while its interface text is the one they were recorded from (the record holds
  its fingerprint). While the text is the same, the set of bodies left out only shrinks, so the fns' cache keys stay
  those of the last build.
- `ZUSTC_DROP_BODIES=0` turns it off; `--no-cache` builds never use it.

## The store shared by projects

With `ZUST_STORE=1` (or `ZUST_STORE=<dir>`), the crates of registry packages are shared between projects and target
directories: a build puts each one's object and expansion in `$XDG_CACHE_HOME/zust/store` (`~/.cache/zust/store`),
and a build of another project that needs the same crate takes them from there in place of expanding and compiling it
(`--time` says `from the store`). rustc's host libraries of registry packages (proc macros, the dependencies of
build scripts) go there too, by the hash they are named by (`--time`: `from the store (rustc)`), except one that may
keep a path of the target directory as a value: its sources name `OUT_DIR` outside an `include!` of the same
statement, or its build script gives a `rustc-env` that names the target directory. Off by default.

- The key is the crate's fingerprint: zustc (the binary's size and time), the settings, the crate's text, its
  features, cfgs and environment, its proc macros (by what rustc built them from), and its dependencies'
  interfaces. Nothing of the project goes in: `OUT_DIR` and `CARGO_MANIFEST_DIR` count only when the crate or a
  dependency names them in its text (an `include!` of a file in `OUT_DIR` is expanded into the text already), and the
  proc-macro stubs' paths are taken relative to the target directory.
- Each file is checked against its hash when it is taken; one that does not match makes the entry a miss, and the
  entry is removed. Files are copied, never linked. The store's directories are `0700`.
- The store keeps within a budget, `ZUST_STORE_MAX` (2G by default): a build that added entries removes the least
  recently used ones until it fits. `zago store stats` shows its size, `zago store gc [--max <size>]` trims it.
- Not shared: the workspace's own crates and path packages (their panic messages name their files), proc-macro
  stubs, and the per-function edit caches (`<crate>.cache`).
- A cold build of a project with serde (derive) and thiserror that another project built takes 2.8–3.1 s in place
  of 8.3–9.1 s with the store alone; what is left is mostly the build scripts, which are built and run in each
  project ([the design and the measurements](reports/2026-12-06-02-shared-store-design.md)).

## Checking

`zago check` prepares the crates as `zago build` does (build scripts and proc macros run), then type checks each
one in dependency order and prints its errors, one line each, instead of compiling it:

```text
error: crate `util`: /path/to/util/src/lib.rs:5:5: mismatched types: expected `u32`, found `&str`
error: crate `util`: /path/to/util/src/lib.rs:11:5: mismatched types: expected `bool`, found `u8`
error: crate `app`: src/main.rs:3:21: mismatched types: expected `String`, found `i32`
error: 3 errors in 2 crates
```

- A build stops at a crate's first error. A check goes on: every fn's body is checked and each one's errors are
  listed, and a crate's errors do not stop the crates that depend on it (a crate uses its dependencies' sources, not
  their objects).
- An error in a dependency's lines (an instance of its generic fn with this crate's types) is shown at the
  dependency's file, once, under the first crate that found it.
- An error of the analysis before the bodies (a name that does not resolve in an item's signature, a malformed
  item) is still the crate's only one, as with `zustc check`.
- A crate whose source cannot be read or expanded (a `macro_rules!` call no rule matches, a proc macro that cannot
  be loaded) has that error. The crates that use it are not checked: there is no interface of it to check them
  with. zago says so (``warning: crate `app` not checked: its dependency `util` could not be read or expanded``),
  and checks the other crates. So is a crate whose build script fails, a proc-macro crate that does not build, and,
  without the proc-macro server, a crate that uses a stub's macro.
- It writes no objects, and a build's objects do not make a crate fresh for it. A crate it found no error in keeps
  what was checked: the fingerprint (`<name>.chk`, the crate's source, settings and dependencies' interfaces, as a
  build's `<name>.fp`) and a mark for each function checked (`<name>.check-cache`; the build's `<name>.cache` is
  read, not written). The next check skips a crate whose fingerprint is the same (`fresh (checked)` with `--time`),
  and in the others checks only the functions that changed. A crate with an error is checked again each time. The
  crates are checked one after another (a build compiles stale crates at once).

### From an editor

`Session::check_workspace_with` is the check an editor runs (zust-analyzer). It takes two more arguments:

- `only`: the crates to check and report. The others are still read and expanded, for the interfaces those crates
  use. A dependency's own bodies are not checked: on a small crate with two dependencies, a check took 60 ms instead
  of 135 ms.
- `overlay`: (path, text) pairs read in place of those files: the documents not saved yet. A module file in the
  overlay is read from it too, and so is a file that `include!` or `include_str!` reads.

In one Session kept between calls, the functions an edit did not change are not checked again.

### As a library

zago is also a library (`zago::resolve`, `zago::compile`). Its `backends` feature is on by default and gives native
code Cranelift and the target `wasm32-unknown-unknown`, as the zustc binary has them. Without the feature
(`default-features = false`), the library does not link Cranelift. It builds native code, build scripts included,
with minclif, the backend zust-core has, and it has no wasm32. The zago binary needs the feature.

## Tests

`zago test` works on nextest's model, not libtest's (mizchi/zust#96). It builds the selected packages' test crates:
the lib's unit tests, each bin's, and each integration test (`[[test]]`, `tests/*.rs`, `tests/*/main.rs`), with the
dev-dependencies. It lists the tests of every executable, then runs each test in a process of its own, over the cores
at once.

```bash
zago test
```

```bash
zago test --lib parse -- --include-ignored
```

- Each test crate (but a `harness = false` one, below) is built with `zustc --test`. That keeps `#[cfg(test)]` items, collects the `#[test]` functions (those a `macro_rules!` makes too: they are
  collected from the expanded source)
  and adds a harness `main` (the crate's own `main` is not called). The harness only lists its tests and runs the
  one named:
  - a panic exits with 101, and a `Result` test that returns `Err` exits with 1;
  - a `#[should_panic]` test runs in a child process, whose exit code and stderr tell whether it panicked with the
    `expected` text.

  So the compiled program needs no `catch_unwind`, threads or output capture. The command line is libtest's
  (`--list --format terse`, `--exact`, `--ignored`, `--include-ignored`, `--skip`, filters), so cargo-nextest can
  run these executables too. Run directly with no arguments, an executable runs its tests one after another, each in
  a child, and prints libtest's report.
- A test passes when its process exits with 0. The runner speaks libtest's command line, so it runs the executables
  `cargo test --no-run` builds as well. The tests compare the two runs (`crates/zago/tests/zago.rs`).
- `cratebench/test.py` runs the cratebench crates' own tests (their upstream repositories) under `zago test` and
  `cargo test`, and compares them test by test. CI checks the crates that matched (`cratebench/test_passing.txt`);
  `cratebench/test_result.md` has every crate's result, with the first error of those zago cannot build yet.
- Tests run in the package's directory, as under cargo. An integration test finds the package's binaries in
  `CARGO_BIN_EXE_<name>`.
- Output: one line per test as it finishes (`PASS [ 0.012s] (3/9) pkg (lib) tests::adds`, or `FAIL`, `TIMEOUT`,
  `SIGNAL`). A failure is followed by its stdout and stderr. A summary comes last. The exit code is 101 when a test
  failed.
- The longest tests start first, ordered by their last times in `target/zust/<profile>/test-times`. A long test that
  starts last would run alone at the end.
- Options:
  - `--lib`, `--bin <name>`, `--bins`, `--tests` and `--test <name>` choose the targets: only those are built (the
    bins too, for `CARGO_BIN_EXE_`);
  - `--no-run` builds them and lists the executables;
  - `--fail-fast` stops starting tests after a failure (by default every test runs, and `--no-fail-fast` is
    accepted).
- After `--`: `<filter>`, `--exact`, `--skip <s>`, `--ignored`, `--include-ignored`, `--list` and
  `--test-threads <n>` (the cores by default). `--nocapture` and `--show-output` are accepted: a failure's output is
  always shown.
- A test still running after 60s is marked `SLOW`, and one running after 300s is stopped and fails
  (`ZAGO_TEST_SLOW`, `ZAGO_TEST_TIMEOUT`, in seconds).
- `test = false` on a target leaves its tests out, unless the target is named (`--lib`, `--bin x`, `--test x`), as under
  cargo. A `harness = false` target is built without the harness (its own `main`, with `cfg(test)`, as cargo builds
  it) and run as one test, named after the target, that passes when it exits with 0. `zago metadata` lists
  the integration tests as cargo does.
- `--target wasm32-unknown-unknown`: each test crate is a wasm module, and each test runs as
  `$CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUNNER <module> <name> --exact` (in this repository the runner is
  `node tests/wasm/run.mjs`). A module starts no child process, so a `#[should_panic]` test runs in its module and the
  runner checks its exit code (101) and panic message. An arithmetic check traps there without a message, so
  `expected` cannot match it.
- `zago test` also runs fenced Rust examples in library documentation. Use `zago test --doc` to run those alone
  or `doctest = false` in `[lib]` to disable them. Filters apply to names like `src/lib.rs - example (line 3)`.
  Compatible edition 2024 examples share a build. Each runs in a separate process.
- Benchmarks are not supported yet.

## Not yet (mizchi/zust#28)

- **A module named like a dependency's library:** a bin's or test crate's own top-level module of a dependency's
  library name (spin's `mod lock_api` beside the library lock_api, in its unit tests) is not told apart from it: the
  crate's modules and the libraries share one namespace. (Two versions of one library build since mizchi/zust#1005,
  proc macros included since mizchi/zust#1562, and a renamed dependency, `common = { package = "crypto-common" }`, is
  the library under that name in its dependent only: `extern=` in the workspace file, as rustc's `--extern common=..`.)
- **Other sources:** git dependencies, other registries, source replacement.
- **No `[patch]`, no resolver of its own, no `doc`.** zago does not read `[patch]`: a package that it replaces with a path is found only when a path
  dependency on that directory was read first, and is otherwise an error ("no directory for the path package").
