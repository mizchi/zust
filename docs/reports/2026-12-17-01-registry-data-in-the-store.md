# Design notes: registry crates' derived data in the store

Date: 2026-12-17

With [mizchi/zust#2193](https://github.com/mizchi/zust/pull/2193) (speculative preparation and kept programs, open
on 2026-12-17), a cold build of bench's `service` app leaves 323 MiB in `target/zust/debug`, against 169 MiB on main.
Half of it is data derived from registry crates, whose sources never change, and most of that is never read again.
This report measures where the bytes go and sorts each file a build keeps by who reads it. It proposes two changes:
stop writing the files only a rebuild of a registry crate would read, and move the rest into the store of shared
outputs (`ZUST_STORE`, [2026-12-06-02](2026-12-06-02-shared-store-design.md)), where builds read it in place. Tracking
issue: [mizchi/zust#2200](https://github.com/mizchi/zust/issues/2200), item 1. The comparison with rustd's store is in
[a comment there](https://github.com/mizchi/zust/issues/2200#issuecomment-7801419461).

## What a target directory holds

Setup:

- bench's `service` app: 26 crates with tokio, serde and tracing, and three proc macros: serde_derive, thiserror_impl
  and tracing_attributes;
- zago built from #2193 at 7d41bb2. The commits since then do not change which files a build writes;
- a 4-core container, one cold build, `ZUST_STORE` unset.

Bytes by file kind (MiB). The own crate is `realworld-service`. Each proc-macro worker is built in its own directory
under `proc-macro-workers/`.

| kind | registry crates | own crate | proc-macro workers (3) |
|---|---:|---:|---:|
| `.pspec` | 60.2 | 11.2 | 28.4 |
| `.cache` | 24.8 | 5.3 | 27.1 |
| `.load` | 23.8 | 0.0 | 6.9 |
| `.prep` | 19.9 | 0.1 | 8.0 |
| `.prog` | 15.0 | 3.4 | 7.5 |
| `.o` | 9.6 | 1.1 | 19.4 |
| `.front-deps` | 4.1 | 5.0 | 2.0 |
| `.items` | 2.4 | 0.0 | 2.0 |
| `.sum-keys` | 1.3 | 0.3 | 1.0 |
| `.prep-in` | 0.0 | 0.0 | 4.4 |
| `.reach` | 0.5 | 0.3 | 0.6 |
| executables | | 5.0 | 12.0 |
| the rest | 0.4 | 0.0 | 0.7 |
| **total** | **162** | **32** | **120** |

On main, the same build leaves 169 MiB. #2193 adds `.pspec`, `.load`, `.prog` (with `.prog2` and `.prog-uses`),
`.front-deps`, `.sum-keys`, `.reach` and `.prep-in`, and the kept texts `.items`, `.macro-defs`, `.macro-aliases`,
`.pub-uses` and `.builtin-macros`, which main makes again in each build that needs them.

- **The proc-macro workers.** Each worker builds its own copy of syn, quote, proc_macro2 and unicode_ident, with
  every file kind above: three copies of `syn.o`, `syn.cache` and `syn.pspec`.
- **The store in use.** `ZUST_STORE` pointed at an empty directory. Two copies of the project were built one after
  the other:

| | wall | `target/` | store |
|---|---:|---:|---:|
| A, empty store | 20.0 s | 253 MiB | 82 MiB |
| B, after A | 4.5 s | 147 MiB | 82 MiB (no change) |

- B took 30 crates from the store and wrote no `.pspec`, `.cache` or `.prog` for them.
- B's target still holds copies of the store's `.o` (9.6 MiB) and `.prep` (19.8 MiB). Restores copy, and do not
  link.
- It also holds `.load` (23.8 MiB) and `.items` (2.4 MiB), made again from the registry sources.
- `build/` holds 56.6 MiB. Of that, 51.3 MiB are the rustc-built host libraries for the proc macros, which are copies
  of the store's `lib` entries.
- With the store on, zago builds proc macros as rustc dylibs wherever it can load them (`native_pms` in
  `crates/zago/src/compile.rs`), so A has no worker directories. The 20.0 s and 4.5 s are single runs.

So a second project pays 147 MiB even with the store on, and about 107 MiB of that comes from registry crates.

## Who reads what

Each file of a registry crate (`CrateSpec::shared`) falls into one of three groups.

**1. The link's input.**

- `.o`.
- On the store's path, the host libraries in `build/deps`.

**2. What its dependents read when one of them is built.**

- `.fp`, which goes into their fingerprints.
- `.iface`, the interface hash, kept under the text's key.
- `.prep`, from which `stub::interface_text` is made.
- `.items`, the stub items of the interface, kept under the text's key (`dep_stub_items`).
- `.macro-defs`, `.macro-aliases`, `.pub-uses` and `.builtin-macros` (`kept_text_by`). Each is kept under the
  compiler id and keys of the dependency's own text: nothing of the dependent goes into them.
- `.load`, the loaded text and file map (`cached_load`). Its key is `load_key`: the files with their stamps, and the
  variables read.
- `.rmeta`, under `ZUSTC_RMETA` only.

**3. What only a later build of the crate itself reads.**

- `.pspec`, `.cache`, `.check-cache` and `.bodies`, opened by `build_one` and `check_one` for the crate being built.
- `.prog`, `.prog2` and `.prog-uses`, `.front-deps` and `.sum-keys`, beside the crate's own cache path.
- `.reach`, `.fp2`, `.chk`, `.chk2`, `.check-record` and `.prep-in`.

Group 3 serves the edit loop of a crate that changes. A registry crate's text cannot change (the version is in its
path), so the crate is built again in the same target only when its `.fp` changes. That happens for three reasons:

- **A new compiler.** Every crate's `.fp` changes and every crate is built again. Whether group 3 made by the old
  compiler would still hit is not checked here; the store keeps the old compiler's entries apart in any case.
- **New features or cfgs.** The crate gets a new text. The store already keeps the outputs under the old `.fp`, so
  switching back is a hit.
- **A dependency's new interface.** This happens after a `cargo update` of the dependency alone. It is the one case
  where per-function codegen (`.cache`) could be reused, and it rebuilds the affected crates once.

The edit scenarios measured here do not rebuild a registry crate. Cold builds write 106 MiB of group-3 data for
registry crates and 71 MiB for workers. An unchanged `zago check` can still read `.chk` to skip those crates.
The [2026-12-06 design](2026-12-06-02-shared-store-design.md)
(Question 1 (c)) already left `.cache` out of the store, for the same reason.

## Proposal

1. **Omit group-3 build caches for shared crates.** This covers the crates of the proc-macro workers too. Retain
   each target's `.chk` freshness record so a second unchanged `zago check` can skip a registry crate. A registry
   crate that needs rebuilding gets a cold build. This change is independent of the store.
2. **Build a worker's crates with the build's store.** A worker's crates are registry crates. Today they are built
   with `Options::default()`, with no store, so each worker builds syn again. With the store, syn is built once per
   set of features. The worker's directory then keeps only the executable, its stamp and the stub.
3. **Put groups 1 and 2 in the store, and read them there in place.**
   - The entry under `.fp` holds `o` and `prep`, and `rmeta` when there is one.
   - The kept texts of group 2 (`.items`, `.macro-defs`, `.macro-aliases`, `.pub-uses`, `.builtin-macros`, `.iface`)
     already carry their own keys. Each becomes a blob of the store under that key, written once and never changed,
     and a reader computes the key and opens the blob.
   - `.load` becomes a blob under `load_key`. Registry paths are the same for all of a user's projects, so all of them
     can share it.
   - The target keeps no copy. The link reads the entry's `o` where it is.
4. **Without `ZUST_STORE`, use a store inside the target** (`target/zust/store`). That way a shared crate takes one
   path through the code whether a user store exists or not. Turning the user's store on by default is a later
   decision (Question 4).
5. **Make garbage collection safe for builds that read in place.** Acquire a shared lock before looking up an
   entry and retain it until every reader, worker and the linker have finished using its files. A missing entry at
   lookup is a cache miss. GC takes an exclusive lock without waiting and skips entries it cannot lock. See
   Question 7 for the lock lifetime and eviction order.

An estimate for `service`, not a measurement:

| | now | after 1–3 |
|---|---:|---:|
| each project | 323 MiB | about 40 MiB for the own crate and build scripts, plus about 12 MiB of executables when using the native worker path |
| once per user | none | about 56 MiB of registry `o`, `prep`, `load` and `items`, plus one copy of the workers' crates (at most 36 MiB) |

The rustc host libraries (51 MiB) are counted only on the store's proc-macro path; see Question 6.

## Questions

### 1. Group 3 of shared crates

- (a) keep it as now.
- (b) omit the build caches and keep check freshness records.
- (c) put it in the store too.

Recommendation (b) keeps routine checks fresh. A dependency interface change can still require a cold rebuild
of its affected registry crates. (c) shares state whose only reader is the next build of the same crate
under a new `.fp`. If (b) turns out to cost too much after `cargo update`, keep `.cache` alone, and measure it first
(see "Measuring").

### 2. Where groups 1 and 2 live

- (a) copies in the target, as now.
- (b) the store, read in place.
- (c) hard links from the target into the store.

Recommendation: (b). Copies are what doubles a project. A hard link is safe only if nothing ever writes the target's
name in place. A crate that stops being shared (a `[patch]` or a path override) would write its `.o` under the same
name, so a link needs every write to go through `fsw::replace`. (b) removes the question.

### 3. Blobs and entries

- (a) an entry under `.fp` that holds every file of groups 1 and 2, all made when the crate is stored.
- (b) the same, but files can be added to an entry later, each with its own line in `sums`.
- (c) the entry under `.fp` for `o`, `prep` and `rmeta`; each kept text a blob under its own key.

Recommendation: (c). The kept texts are made lazily, only when a dependent needs them, and their keys already exist.
Under (a) the store would have to make all of them up front, and (b) gives up immutable entries. A blob costs one
file. `service` would have about 7 blobs per shared crate, `load` included: under 200 files in all.

### 4. When `ZUST_STORE` is unset

- (a) as now: no store, and every file in the target.
- (b) a store inside the target, with the same code as the user's store.
- (c) the user's store on by default.

Recommendation: (b) now, and (c) after step 3 has run with GC in place for a while. (b) removes duplicates only within
one target (three copies of syn in the workers), but it keeps one code path, so (c) becomes a change of default.
(c) is what saves disk across projects. It also changes the proc-macro path (Question 6), and CI caches that save
only `target/` would need to save the store too.

### 5. The store's layout

- (a) a directory per entry and a file per blob, as now.
- (b) packs of records, sealed by content hash, as rustd does.

Recommendation: (a). Packs pay off with many small records, such as rustd's per-function entries. Per-crate entries
and blobs number in the hundreds. Revisit if the store ever holds per-function records.

### 6. rustc's host libraries

On the store's path these are the proc-macro dylibs and their rlibs: 51 MiB, copied into `build/deps` in each
project.

- (a) copies, as now.
- (b) rustc reads them from the store: `--extern` and `-L dependency=` pointing into the entries.
- (c) hard links.

Recommendation: try (b), and fall back to (c) if rustc never writes through an existing file. Two things are
unverified here: whether rustc accepts the store's file names for `-L dependency=` lookups, and how rustc replaces
an existing output.

### 7. GC while builds read in place

- (a) a grace period: touch on use, never remove an entry used in the last hour, and treat a missing entry as a miss.
- (b) a lock: shared for builds, exclusive for GC.
- (c) reference counts.

Recommendation (b) uses stable lock files outside the entries. Builds acquire the shared lock before checking
whether an entry exists and hold it through the last read, including the linker's exit for object files. GC
takes the exclusive lock without waiting, rechecks the entry's last-use time under that lock, and removes the
entry while still holding the lock. Neither side unlinks the lock file. Process exit releases held locks.
A grace period can prioritize recent entries for retention. Even an explicit `zago store gc` reset skips entries
that are in use, so builds may temporarily keep the store above its budget.

## Measuring

- **A disk KPI in `bench/realworld.py`.** Report the target's bytes after the cold build and after the edit
  scenarios, by kind, and the store's bytes when it is on. Today the KPI job reports times only, and
  `budget::sizes_within_budget` covers the per-function cache of the gen apps, not a project with registry
  dependencies.
- **A counter in `--time`** for reads of the group-3 build caches proposed for removal. Track reads of the retained
  `.chk` records separately. One scenario should bump a dependency's version and time the rebuild with and
  without `.cache` (Question 1).
- **The edit-loop KPIs.** Measure repeated unchanged `zago check` with `.chk` retained and confirm that it skips the
  same registry crates. Measure the build and link times with in-place reads and shared locks.
- **A test with two target directories and one store.** The second target holds no `.o`, `.prep` or `.load` of a
  registry crate, and it links. Run GC after lookup and before the linker opens the object, and verify that
  the object stays available through link completion. Deleting the entry between builds causes the next build
  to rebuild the crate.
- `ZUSTC_ITEMS_VERIFY` already makes the kept texts again and compares them. It covers the blobs as well.

## Order

1. After #2193 merges: it adds most of group 3, and it is already large.
2. The disk KPI, so that each step has a number.
3. Step 1 omits group-3 build caches for shared crates and worker crates. The upper estimate for `service` is
   177 MiB in savings before accounting for retained check records.
4. Step 2: worker builds use the build's store.
5. Step 3: blobs and in-place reads, and a store inside the target when `ZUST_STORE` is unset (Questions 2–4, 7).
6. The user's store on by default (Question 4 (c)), decided on the measurements of step 3, together with Question 6.
7. rmeta B ([mizchi/zust#1288](https://github.com/mizchi/zust/issues/1288)): its binary, indexed interface becomes a
   file of the entry, and over time it replaces `prep`, `items` and the kept texts that dependents read.

Out of scope here:

- per-function records in packs, as in rustd;
- workspace crates shared across worktrees ([2026-12-06](2026-12-06-02-shared-store-design.md) Question 1 (b)): their
  objects name their files in panic messages.
