# Real-world apps under four build tools: zago, cargo, forge (and blaze)

Date: 2026-12-07

[The real-world benchmark](2026-12-07-02-realworld-bench.md) compared zago with cargo on four application-shaped
programs. `bench/realworld.py` now runs the same scenarios with other build tools too (`--tools`):

| tool | what it is | how it builds here |
|---|---|---|
| zago | zust's cargo-compatible builder, with zustc in-process | `zago build` (debug, no `-O`) |
| cargo | rustc with LLVM | `cargo build` (debug profile, incremental) |
| forge | [0xtlt/forge](https://github.com/0xtlt/forge): rustc's front end with forge's code generator in place of LLVM, through a CLI that wraps cargo and keeps a store of compiled crates | `forge build` (debug profile), with an empty store of its own before the cold build (`FORGE_STORE`) |
| blaze | [indexable-inc/blaze](https://github.com/indexable-inc/blaze): a cargo replacement whose daemon keeps the workspace compiled | `blaze build`, after `blaze stop` for the cold build (not measured here, see below) |

For each tool and app: the cold build, whether the program prints `expected.txt`, and the median time of 3 builds for
no-op, edit-app (a line at the start of `fn main`) and edit-type (a doc comment on a type with derives).

In short:

- **errors, the smallest app (4 crates):** zago's edit builds are the fastest of the three tools, at 0.5-0.8x the
  others' times.
- **async and service (14 and 26 crates):** zago's edit builds take 7-21x the others' times, and its no-op builds 11-12x.
- **forge against cargo:** forge's edit-app builds are slower than cargo's in all four apps, and its edit-type builds
  are faster in two (async and derive).

## How it was measured

```
python3 bench/realworld.py --reps 3 --no-valgrind --tools cargo,forge
```

- **Machine:** 4 cores (Intel Xeon @ 2.30 GHz), shared, so times move by 10-30% from run to run.
- **zago:** main `f9a7a93` with [mizchi/zust#1393](https://github.com/mizchi/zust/pull/1393), the fix without which
  service does not build.
- **cargo:** rustc 1.100.1.
- **forge:** v0.1.6, built from source at `8fbccec` with its plugin for rustc 1.100.1 (the same rustc as cargo's).

## Results

Times: cold in seconds, the other scenarios in milliseconds.

| app | scenario | zago | cargo | forge |
|---|---|---:|---:|---:|
| async | cold | 10.1 | 5.2 | 5.0 |
| async | no-op | 288 | 26 | 23 |
| async | edit-app | 3817 | 182 | 361 |
| async | edit-type | 3497 | 503 | 315 |
| async | run | crash (mizchi/zust#1338) | pass | pass |
| derive | cold | 6.6 | 4.5 | 5.2 |
| derive | no-op | 62 | 20 | 22 |
| derive | edit-app | 1268 | 531 | 618 |
| derive | edit-type | 1816 | 1051 | 771 |
| derive | run | pass | pass | pass |
| errors | cold | 3.9 | 2.5 | 2.6 |
| errors | no-op | 42 | 19 | 19 |
| errors | edit-app | 149 | 204 | 301 |
| errors | edit-type | 187 | 242 | 300 |
| errors | run | pass | pass | pass |
| service | cold | 21.9 | 6.5 | 6.2 |
| service | no-op | 354 | 31 | 30 |
| service | edit-app | 5818 | 281 | 508 |
| service | edit-type | 6591 | 397 | 420 |
| service | run | pass | pass | pass |

zago's time over each tool's:

| app | tool | cold | no-op | edit-app | edit-type |
|---|---|---:|---:|---:|---:|
| async | cargo | 1.9x | 11.2x | 20.9x | 7.0x |
| async | forge | 2.0x | 12.4x | 10.6x | 11.1x |
| derive | cargo | 1.5x | 3.1x | 2.4x | 1.7x |
| derive | forge | 1.3x | 2.8x | 2.1x | 2.4x |
| errors | cargo | 1.6x | 2.2x | 0.7x | 0.8x |
| errors | forge | 1.5x | 2.2x | 0.5x | 0.6x |
| service | cargo | 3.4x | 11.5x | 20.7x | 16.6x |
| service | forge | 3.6x | 11.8x | 11.5x | 15.7x |

## Findings

### 1. zago is the fastest tool when the crate graph is small

On errors (thiserror and anyhow, 4 crates), zago's edit-app build takes 149 ms, against cargo's 204 ms and forge's
301 ms. The function-level cache pays off when there is little else to do: an edit recompiles the functions that
changed and relinks. The other tools go through rustc, which parses and expands the whole edited crate again
before its incremental caches apply.

### 2. With a large graph, zago's own work on the dependencies dominates

On service, zago takes 5.8-6.6 s for an edit where cargo takes 0.3-0.4 s and forge 0.4-0.5 s. Its no-op takes
288-354 ms where both other tools take about 30 ms. The causes are the ones the earlier report found:

- An edit re-prepares the dependency crates' text, in `(prepare)` and zustc's `prep` and `refs`.
- A no-op hashes every crate's text (mizchi/zust#1353).

Neither tool compared here has this cost. Each keeps its dependency crates as compiled artifacts (rmeta and rlib),
which is what `ZUSTC_RMETA` (mizchi/zust#1287) is to give zago.

### 3. forge: no faster than cargo on debug edits

forge replaces LLVM, so it can only change the time of code generation. In a debug build:

- **edit-app:** slower than cargo's in every app (361 against 182 ms in async, 508 against 281 ms in service). cargo's
  incremental compilation reuses the codegen units an edit leaves alone. forge's code generation seems to redo more
  of the edited crate (not traced further here). Its store is per crate, so it helps the crates that did not change,
  not the one that did.
- **edit-type:** faster than cargo's in async and derive (315 against 503 ms in async, 771 against 1051 ms in
  derive): the derives' expansion changes much of the crate, which cargo's incremental compilation reuses little of.
  A little slower in errors and service (300 against 242 ms, 420 against 397 ms).
- **cold builds:** about cargo's, with an empty store.

forge aims at release builds (run time and binary size against LLVM's), which these scenarios do not measure.

### 4. Every tool's program prints the expected output, except zago's async

The async app crashes under zago, as before (mizchi/zust#1338, a miscompile of `Rc` cloned from `Default::default()`).
forge's programs print the same as rustc's for all four apps.

## blaze: not measured here

blaze could not be run in this environment:

- **From source:** blaze is built by blaze. Its crates use its own syntax (`using`), so `cargo build -p blaze-cli` stops
  in `blaze-own`.
- **The newest release, 0.20261203.1:** has no x86-64 Linux build.
- **The last release that has one, 0.20261027.0:** the one `bench/vs_blaze.py` used. It downloaded and matched its
  SHA256SUMS, but this session was not allowed to run a downloaded binary.

`bench/realworld.py` supports blaze all the same: on a machine with blaze, `--tools cargo,blaze,forge` (or `$BLAZE`)
adds its column. It stops the daemon before the cold build and leaves it up for the others, as `bench/vs_blaze.py` does.

## Next

- Measure blaze where it runs (macOS or ARM64 Linux, or a newer release with an x86-64 build).
- Run forge's release builds (`--release`) and compare the programs' run time, which is what forge is for.
- The large-graph gap is the work in progress on prepared dependency interfaces (mizchi/zust#1287) and no-op
  freshness (mizchi/zust#1353). This table shows the effect of each against both other tools.
