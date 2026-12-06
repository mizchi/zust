# Design notes: a store of per-crate outputs shared by projects (F)

Date: 2026-12-06

Candidate F of the [forge survey](2026-12-06-01-forge-survey.md): put the per-crate outputs of zago and `zustc build`
in a store keyed by content and shared by projects and worktrees, so the second project that uses a dependency, or a
new worktree, does not compile it again. This report records what the outputs depend on today, what
[kache](https://github.com/kunobi-ninja/kache) (a compiler cache for rustc) does and whether it can serve zust, the
result of putting kache in front of zago, and the questions to decide before any work. Tracking issue:
[mizchi/zust#1049](https://github.com/mizchi/zust/issues/1049).

## What a workspace build keeps

zago and `zustc build` build a workspace crate by crate (`build_workspace` in `crates/core/src/session/build.rs`)
and keep, per crate, in `target/zust/<profile>/`:

| file | what | role |
|---|---|---|
| `<crate>.o` | the crate's object | the link's input |
| `<crate>.iface` | the crate's interface (its items, as stubs) | what its dependents are checked against |
| `<crate>.prep` | its source after macro expansion | the next build's fingerprint compares it |
| `<crate>.fp` | the fast fingerprint | a no-op build stops here without reading the source |
| `<crate>.fp2` | the precise fingerprint (`precise_fp`) | a build whose expanded source and used dependency items are unchanged reuses `.o` |
| `<crate>.cache` | the per-function cache | an edit build compiles only the changed functions |

The fingerprints hash:

- the compiler: `compiler_id()` in `crates/core/src/session.rs`, the size and mtime of `/proc/self/exe`;
- the opt level and the backend, and whether the crate is a library;
- `add_crate_cfg`: the edition, features, cfgs, the crate's compile-time environment (`CrateSpec::env`), the names
  it gives its dependencies, and for a proc macro the path, size and mtime of its dylib;
- the expanded source and its display file names, and the interfaces of the dependencies (for `.fp2`, only the
  items reachable by name from the crate).

Measured on a project with serde (derive), thiserror and a path crate with a `cc` build script, the parts that name
the project are:

| crate | part that names the project |
|---|---|
| registry crate without a build script (e.g. `cfg-if`) | none: its display paths are absolute paths in the Cargo registry, the same for every project of the machine |
| registry crate with a build script (`serde_core`, `serde`, `thiserror`) | `OUT_DIR` in its environment (`target/zust/debug/build/<pkg>-<hash>/out`) |
| proc macro (`serde_derive`, `thiserror_impl`) | its stub source (`target/zust/debug/proc-macro-stubs/<crate>.rs`) and the path and mtime of its dylib (`target/zust/debug/build/deps/lib<crate>-<hash>.so`) |
| a crate depending on a proc macro (`serde`) | the proc macro's stub file name, through the dependency's display names |
| workspace and path crates | `CARGO_MANIFEST_DIR`, `CARGO_MANIFEST_PATH`, `OUT_DIR`; display paths are workspace-relative |

So a registry crate without a build script, whose dependencies are such crates too, would already get the same key in
every project; the others need the key normalized.

zago builds proc macros and build scripts with rustc itself: `$RUSTC`, or `rustc` (`crates/zago/src/build_script.rs`),
called directly, not through `RUSTC_WRAPPER`, with its own cache key (`rustc_id()`: `rustc -vV` and the path).

## kache

kache (read at commit `ac91b56`) is a `RUSTC_WRAPPER` that caches the outputs of rustc, and of C, C++ and CUDA
compilers through shims named after them.

- Store: blobs addressed by BLAKE3 (`store/blobs/ab/…`), and an index in SQLite. The crates are `kache-store`
  (rusqlite, blake3, serde, toml) and the binary.
- Key: the compiler's version, the arguments, the source files the dep-info lists, the environment variables the
  compile reads, with the paths normalized to sentinels (`/kache/workspace`, `/kache/.cargo`, `/kache/profile`) so
  checkouts and users share entries.
- Restore: reflink, else a hard link for outputs nothing rewrites, else a copy.
- `seed_new_targets` copies the registry crates' outputs into a new target directory before Cargo runs.
- GC with a size budget, a `dup` metric (bytes stored more than once), `kache explain` (why a compile missed).
- C compilers: `kache init --shims` makes links named `cc`, `gcc`, `clang` … to kache in a directory put first on
  `PATH`.

kache cannot cache zustc: it recognizes only rustc and C-family compilers, and passes anything else through
unchanged. What it shows is that the design below is the one a tool in daily use converged on: blobs by content, an
index, paths normalized to sentinels, reflink or copy on restore, a GC with a budget.

## kache in front of zago

Tried on 2026-12-06 with kache 2.5.0 (its own cache directory and configuration, local store only) on a project
with serde (derive), thiserror and a path crate whose build script compiles a C file with `cc`. zago builds 12
units of it with rustc (the proc macros, syn, quote, proc-macro2, unicode-ident, and the build scripts) and the
other crates with zustc. Times are of `zago build` after removing `target/zust`:

| | cold build |
|---|---:|
| zago, rustc as is | 8.9 s |
| zago, `RUSTC` = a script running `kache rustc "$@"`, first build | 10.4 s |
| the same, again (zago as it is) | 10.3 s: 5 of 12 rustc units hit |
| the same, zago's host-library hash on contents and without paths (a local change, not committed): again in the same project | 3.4 s: 12 of 12 hit |
| the same, in a copy of the project in another directory | 3.3 s: 12 of 12 hit |

- kache takes zago's rustc calls as they are: zago passes `--crate-name`, `--emit=link,dep-info` and `--out-dir`,
  which is what it needs.
- With zago as it is, a unit hits only if no dependency of it has a build script. zago names each host library by a
  hash (`-C metadata`, `host_libs_rustc` in `crates/zago/src/build_script.rs`) of, among others, its dependencies'
  artifacts by size and mtime (`file_fp`), the files of its `OUT_DIR` by path, size and mtime, and the `--extern`
  paths. A new build writes new files, so proc-macro2 gets a new hash, and every unit above it a new command line.
  Across projects the paths differ as well.
- Hashing the dependencies' artifacts and the `OUT_DIR` files by content, with the paths relative to `OUT_DIR` and
  the `--extern` names without their paths, every unit hits, also from another directory. The cold build drops from
  8.9 s to 3.4 s: in a project with proc macros, most of a cold zago build is rustc building syn and its friends,
  not zustc. The change tried replaced `file_fp` everywhere, which also makes every no-op build read the packages'
  files; a real one would hash contents only for the artifacts and `OUT_DIR`, or cache the hash by size and mtime.
- C compiles: with `kache init --shims DIR` and `DIR` first on `PATH`, the `cc` call of the build script hits on the
  second build (its `-E` probe does not).
- The remaining 3.3 s is zustc compiling the zust crates, the build scripts running, and kache restoring. kache
  cannot help there: that part is what F would store.

## Questions

### 0. Before the store: make zago's host-library hash reproducible

Not a question of the store, but the trial shows it is the cheapest step: with the hash on contents and without
paths, kache (or sccache) in front of zago already removes most of a cold build in a project with proc macros, and
a store of zago's own would need the same property for these units. Recommendation: do it first, as its own pull
request (the hash of the artifacts and of `OUT_DIR` by content, cached by size and mtime; paths relative to
`OUT_DIR`; extern names without paths), and document `RUSTC` through kache.

### 1. What the store holds first

- (a) registry crates only. Their source is immutable (a registry path carries the version), the key needs only
  `OUT_DIR` and proc macros normalized, and they are most of a cold build: the project above has three registry
  crates and two proc macros (with syn, quote and proc-macro2, built by rustc) against two crates of its own.
- (b) also workspace crates, across worktrees: the workspace path must be remapped in the key and in the panic
  locations compiled into the object, as forge does with `/forge-workspace`.
- (c) everything, with the edit cache (`.cache`) too.

Recommendation: (a). (b) changes what the binary contains (panic messages name the file), which needs its own
decision; (c) shares a per-function cache whose entries are only useful to the next edit of the same checkout.

### 2. What an entry holds

- (a) `.o` alone. A hit still parses and expands the crate to compute the key.
- (b) `.o`, `.iface` and `.prep`: a hit restores what the dependents need without expanding the crate.

Recommendation: (b), keyed by what `.fp2` hashes once normalized; `.fp` and `.fp2` are written locally after a
restore. Not `.cache`.

### 3. The key

- The compiler: `compiler_id()` is the size and mtime of the binary. Shared by projects of the same binary, it is
  enough; a content hash of the binary costs a read of about 30 MB per process. Keep it, and say so.
- The environment: hash only the variables the crate reads (`env!`, `option_env!`, and those its build script's
  `rerun-if-env-changed` names), not the whole `CrateSpec::env`. `OUT_DIR` then counts only where the crate reads
  it as a string (rare: `include!(concat!(env!("OUT_DIR"), …))` is expanded, so the included text is already in
  the key). Alternatively, replace `OUT_DIR` by a sentinel, as kache does.
- Proc macros: the dylib's content hash in place of its path and mtime, and the stub's content in place of its
  path.

Recommendation: the variables as read, and content hashes for proc macros. Sentinels where a path ends up in the
output (only (b) of question 1).

### 4. Where, and when

- Location: `$ZUST_STORE`, else `$XDG_CACHE_HOME/zust/store`, else `~/.cache/zust/store`.
- On by default or opt-in: opt-in (`ZUST_STORE=…` or a zago flag) until the hit rate and the GC are measured.
- GC: a size budget (say 2 GiB), least recently used first, run at the end of a build that wrote to the store, as
  kache does; `zago store gc` and `zago store stats` (with kache's `dup`).

Recommendation: as listed.

### 5. Integrity

- The directory 0700, created by the user; entries written to a temporary name and renamed.
- Each blob named by its hash and checked on restore (a mismatch is a miss, and the blob is removed).
- Restore by reflink, else a copy. No hard links: zago rewrites `.o` in place.
- No external crates: the hash is the repository's own (`KeyHasher`, 128 bits) and the index is a directory of
  small files, not SQLite.

Recommendation: as listed.

## Next

Decide 0–5. The first step of the store after that is small: registry crates without a build script (and none
below them) already have a project-independent key, so storing and restoring their `.o`, `.iface` and `.prep`
measures the hit rate and the saving before the normalization of `OUT_DIR` and proc macros is written.

## Decided, and done

On 2026-12-06 the recommendations of 0–5 were taken as they are, to remove the project's paths from the keys first,
so that later ideas of this kind (a cache in front of rustc, a store) can build on them. Done in
[mizchi/zust#1052](https://github.com/mizchi/zust/pull/1052):

- **0.** zago names a host library by what its dependencies were built from (their own hashes; for a path package,
  its files too), the contents of its `OUT_DIR` by path relative to it (remembered by size and mtime in
  `build/content-hashes`), and its build script's output with `OUT_DIR` written `$OUT_DIR`. A test builds a proc
  macro whose dependency includes a file from `OUT_DIR` into two target directories, and finds the same names.
- **3.** The fingerprints (`.fp`, `.fp2`, the expansion's key) leave the values of `OUT_DIR`, `CARGO_MANIFEST_DIR`
  and `CARGO_MANIFEST_PATH` out when neither the crate nor a dependency names them in its text. They take a proc
  macro by what rustc built it from (`CrateSpec::proc_macro_key`, which zago gives) in place of its dylib's path and
  time, display names relative to the target directory, and `.fp2` the dependencies by name in place of their index
  in the workspace.
- **1, 2, 4, 5.** `ZUST_STORE=1` (or a directory) and `crates/core/src/store.rs`, as the store recommended. It
  holds registry crates (`CrateSpec::shared`). It is opt-in, keeps a 2 GiB budget (`ZUST_STORE_MAX`), and adds
  `zago store stats` and `zago store gc`. Its directories are 0700, and each file is checked against its hash.
  Three changes from the recommendations:
  - The key is the fast fingerprint `.fp`, not `.fp2`: it is computed before the expansion, so a hit skips the
    expansion as well as the compilation.
  - An entry holds `.o` and `.prep`. `.iface` is not in it: the build computes the interface hash from the text
    before it looks up the store.
  - A restore reads, checks and writes each file, which is a copy; there is no reflink.

On the same project as above, with the store filled by another project: zustc's part of a cold build takes 1.1 s in
place of 1.9 s, as serde_core, serde and thiserror come from the store. With kache in front of rustc as well, the
whole build takes 2.5–2.9 s in place of 8.9 s.

Then, in the same pull request:

- zago runs rustc through `RUSTC_WRAPPER` (and `RUSTC_WORKSPACE_WRAPPER` for members), as cargo does, so kache or
  sccache needs no `RUSTC` trick.
- rustc's host libraries are built side by side: each wave of those whose dependencies are built, up to the jobs.
- They are in the store too, for registry packages, keyed by the hash they are named by. rustc is given
  `--remap-path-prefix=<target dir>=/zago-target`, which makes the library the same file in every target
  directory (a test checks the bytes), so a library from the store fits the dependents built here. With the store
  alone, no kache, the same project builds cold in 2.8–3.1 s in place of 8.3–9.1 s, when another project filled the
  store. Of what is left, about 2 s is the build scripts (built and run in each project) before zustc's 1.2 s.

Known limits:

- The project's own crates and path packages are not shared (question 1 (b)).
- A crate that reads `OUT_DIR` in a way its text does not show is keyed without it: a proc macro that reads the
  environment while it expands, or `env!(concat!("OUT", "_DIR"))`.
- `compiler_id` is still the size and mtime of the binary. A zago rebuilt from the same source starts a new set of
  entries.
