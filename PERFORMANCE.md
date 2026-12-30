# Performance

The KPIs were measured <!-- measured -->2026-12-30, 9347c13<!-- /measured --> by CI on each push to main (bench.yml runs
`bench/ci_bench.py`, then `scripts/update_readme.py` writes them here and their summary in the
[README](README.md#speed)). Times come from shared GitHub Actions runners and vary by about ±20%; the instruction
counts (valgrind) do not. How to measure a change yourself: [CONTRIBUTING.md](CONTRIBUTING.md).

## KPIs

Build speed, build cache size and LSP latency on generated programs of 1000 / 5000 functions (`bench/ci_bench.py`).
In parentheses: the instruction count (valgrind), which does not vary with the runner:

<!-- auto:kpi -->
| KPI | gen1000 | gen5000 |
|---|---:|---:|
| cold build | 47 ms | 127 ms |
| no-op build | 1.0 ms (0.3 M) | 1.0 ms (0.3 M) |
| build after editing one function | 2.1 ms (0.9 M) | 4.6 ms (1.8 M) |
| `check` | 1 ms (0.6 M) | 1 ms (1.8 M) |
| build cache on disk | 64.5 KiB | 282.1 KiB |
| binary | 325.5 KiB | 1559.8 KiB |
| cold build peak RSS | 50.2 MiB | 93.8 MiB |

| zust-analyzer (zustc's own sources) | |
|---|---:|
| p50: definition, hover, completion, references, rename | 0.21 ms / 0.12 ms / 0.67 ms / 14.21 ms / 0.31 ms |
| startup until indexed | 126 ms |
| peak RSS | 394.5 MiB |
<!-- /auto:kpi -->

Every change is also measured on its own with `python3 bench/kpi_track.py`, so that small increases that add up stay
visible: [bench/kpi_log.md](bench/kpi_log.md) has one row per change with its effect (Δ) and the total since the
reference (Σ). The [benchmark history](https://mizchi.github.io/zust/benchmarks/) has the CI numbers of every commit.

The dashboard measures repeated commands. A successful standalone `check` can reuse validated body summaries in
`$XDG_CACHE_HOME/zust/check` (default `~/.cache/zust/check`, 256 slots). Use `--no-cache` to measure a full check.
The build cache size above measures the `.cache` file. To measure total disk use, include all output sidecars.
Large standalone builds can save the prepared source and item boundaries in `<output>.front`, the program in
`.prog`, and data for editing function bodies and integer literals in `.bodies` and `.literals`. The body cache
can recover an unchanged source prefix from the edited input after verifying the full original source.
A decimal initializer edit in an unchanged function structure can reuse the item split. The crates edit changes a plain print literal. Native development builds can update
its private object data using `.messages` metadata and relink. Changes to formatting, other code or dependencies
still go through the compiler.

### Measuring startup on x86-64 Linux

On a warm cache, processing a no-op build can take fewer instructions than starting the dynamic loader.
To measure the cost of starting a statically linked compiler, build this optional variant from the repository root.

```sh
rustup target add x86_64-unknown-linux-musl
cargo rustc --release --locked --target x86_64-unknown-linux-musl --bin zustc -- -C relocation-model=static
compiler=target/x86_64-unknown-linux-musl/release/zustc
file "$compiler"
```

This produces a non-PIE compiler, so its executable code has a fixed load address. Keep the default build when
you need a position-independent executable. The flag applies only to the compiler binary. Compiling and linking
programs with it still requires the usual [host tools](README.md#requirements).

To compare instructions, run the following commands with each compiler, using a separate temporary directory
for each run. The first invocation populates the cache. The second measures the same command with a warm cache.

```sh
work=$(mktemp -d)
python3 bench/gen.py 5000 > "$work/main.rs"
"$compiler" "$work/main.rs" -o "$work/app"
valgrind --tool=cachegrind --cachegrind-out-file="$work/counts" "$compiler" "$work/main.rs" -o "$work/app"
```

The dashboard uses the standard release build in `target/release`. Its measurements include that build's startup costs.

### Building with profile-guided optimization

On an x86-64 GNU/Linux host, build all three tools from one checkout with the same
Rust toolchain and a locked training application.

```sh
rustup component add llvm-tools-preview
rustup target add x86_64-unknown-linux-musl
python3 scripts/build_profiled.py --static-cli
export PATH="$PWD/target/profiled/bin:$PATH"
```

The script instruments the compiler, package manager and language server. It builds
a small catalog application with native proc macros, rebuilds it after an edit,
checks the output and exercises standalone Rust programs and editor queries. LLVM
merges the resulting counters for a second release build. The script keeps the
training project and its caches separate from existing projects. It can also run
with `--offline` once Cargo has downloaded the locked dependencies.

`--static-cli` selects a non-PIE, statically linked musl `zustc` for short-lived invocations.
The profiled GNU builds of `zago` and `zust-analyzer` include their compiler libraries.
Omit the flag to build all three executables with the GNU profile. The published
tools go in `target/profiled/bin` by default. `--output DIR` puts them in `DIR/bin`.

To compare these executables using the dashboard's standard paths, use a clean
worktree of the same commit. The benchmark commands below need the usual
dependencies, including Cachegrind, and may fetch the real-world fixtures.

```bash
work=$(mktemp -d)
git worktree add --detach "$work/tree" HEAD
mkdir -p "$work/tree/target/release"
cp target/profiled/bin/{zustc,zago,zust-analyzer} "$work/tree/target/release/"
(
    cd "$work/tree"
    unset CARGO_TARGET_DIR ZAGO
    mkdir -p out
    python3 bench/rustc_ratio.py measure --reps 5 --out "$work/ratios.json"
    python3 bench/kpi_track.py profiled --dry-run \
        --only gen5000,traits,crates,patterns,lsp,line-edits,rw-errors,rw-derive,rw-async,rw-service
)
git worktree remove "$work/tree"
```

Keep the build variant, CPU allocation and baseline commit with each result.
Compare instruction counts and disk usage separately from elapsed times.

The [local dashboard snapshot](site/dashboard/profiled.json) from 2026-12-28
compares the `--static-cli` build of [4067d52d0](https://github.com/mizchi/zust/commit/4067d52d0466ff415e986a230dae6eccf9887bff)
with a standard release of `39b8953a0`. Both ran on a Ryzen 7 7700 with
Rust 1.101.0 and Valgrind 3.22.0. All 29 metrics improved at least fivefold
against this baseline. The smallest factor was 5.716× for a traits build after adding a line
(270.575 million instructions down to 47.339 million). The service app edit
went from 6,535.849 million instructions to 285.889 million. The LSP session
went from 4.4465 billion to 0.5195 billion, and the gen5000 cache shrank
from 2015.0 to 282.1 KiB.
Counts include process startup and reflect the change in CLI linkage.
Both measurements used the benchmark scripts from `1cc0ba84d` and the
same four cores with both hardware threads enabled.

The [CI history](bench/kpi_log.md) uses standard releases. At `4067d52d0`,
20 of the 23 measurements with a baseline at `39b8953a0` improved at least fivefold.
The other three were the gen5000 no-op build (1.14×), the cratebench no-op builds
(1.11×) and the cratebench app edits (3.37×). Six line-edit measurements were added
later. The optimized comparison includes fresh runs of those six workloads
on both revisions.
For the three builds after inserting a line, the local static CLI used
62.547, 47.339 and 44.812 million instructions for gen5000, traits and patterns.
The standard release on CI used 61.398, 44.722 and 42.333 million respectively.
The two series use different hosts and linkages.

The profiled zago built all 300 crates in the local survey from an empty
artifact store with both proc macros and build scripts restricted to zustc.
The [rustc comparison](site/compare/data/rustc_ratio.json) uses the
standard release on CI. Each application has just one cold sample per
tool. For example, earlier local runs on `15fc684dd` reached 147 of 147
paths in isolation and 144 of 147 during a competing build.

To refresh the local table, run the same `kpi_track.py` command above twice
in the same benchmark worktree. Use the three standard release binaries from
the baseline checkout first, then the three optimized binaries. Use the same
CPU allocation, Cachegrind version and `ZUST_KPI_WORK` path for both runs.
Save the outputs as `baseline.log` and `optimized.log`. From the repository root,
supply the measured commits, date and host details. The command below uses
the metadata from this run.

```sh
python3 scripts/retro/profiled.py --date 2026-12-28 \
    --env 'Ryzen 7 7700 · Rust 1.101.0 · Valgrind 3.22.0' \
    --baseline 39b8953a0 baseline.log --optimized 4067d52d0 optimized.log \
    > profiled.json && mv profiled.json site/dashboard/
```

### Building similarity-rs

The [application snapshot](site/dashboard/similarity.json) compares Cargo with
a profiled zago on the same WSL2 host. Each round builds the
[pinned CLI](https://github.com/mizchi/similarity/commit/8fa7879ac88e80f2c98c00e331f8ad19aa1a33bc)
offline from fresh source, target and tool cache directories. The registry
and OS page cache stay warm. The harness alternates which tool runs first.
It checks all 25 build scripts and 8 proc macros for native compilation,
checks for unexpected rebuilds and compares the CLI output after each edit.

Use a local checkout of `mizchi/similarity` containing the pinned revision.
Fetch its locked dependencies there before timing. From the zust worktree
used to build the profiled tools, run the following commands on Linux.
Set the environment description to match the host and build you used.

```sh
taskset -c 0-3,8-11 python3 bench/similarity_bench.py /path/to/similarity \
    --jobs 4 --reps 6 --zago target/profiled/bin/zago --json samples.json
jq --arg commit "$(git rev-parse HEAD)" --arg date "$(date -u +%F)" \
    --arg env 'Ryzen 7 7700 · Rust 1.101.0 · PGO zago' \
    '{date: $date, commit: $commit, env: $env} + .' samples.json \
    > similarity.json && mv similarity.json site/dashboard/
```

The table shows medians of six paired runs. No other benchmarks ran
at the same time. Starting with this snapshot, both tools record the
first repeat after a cold build separately, as in the Dioxus benchmark.
Cargo took a median of 80.85 ms on that repeat and rebuilt code in 0 of
6 runs. zago took 21.35 ms and rebuilt code in 0 of 6 runs. Each no-change
measurement uses the median of the next three builds. The benchmark
fails if any of those three builds recompiles code.

At [4067d52d0](https://github.com/mizchi/zust/commit/4067d52d0466ff415e986a230dae6eccf9887bff)
zago matched or beat Cargo on 5 of 5 steps. Both tools ran with
four jobs on a Ryzen 7 7700.

| similarity-rs step | Cargo (ms) | zago (ms) | Cargo / zago |
| --- | ---: | ---: | ---: |
| Cold build | 14,457.67 | 13,900.12 | 1.04× |
| No change | 79.30 | 20.80 | 3.81× |
| Message edit | 419.35 | 89.40 | 4.69× |
| Threshold edit | 427.08 | 373.45 | 1.14× |
| Undo | 419.33 | 79.90 | 5.25× |

### Building the Dioxus counter

The [Dioxus snapshot](site/dashboard/dioxus.json) measures a native release
build of the [0.7.10 counter](cratebench/ui/apps/dioxus) with the web
feature enabled. The harness replaces the browser launch with a headless
VirtualDom render and compares its output with Cargo after each step.
The timings cover builds only. They exclude rendering, browser startup,
WebAssembly generation and JavaScript bindings.

Each of the six alternating pairs starts with fresh sources, target
directories and tool caches. The registry and OS page cache stay warm.
The first repeat after the cold build took a median of 135.25 ms with
Cargo and 32.12 ms with zago. Cargo rebuilt code in 1 of 6 repeats,
zago in 0 of 6. The no-change measurement takes the median of the next
three builds, all without recompilation. All 25 build scripts and 20 proc
macros used zustc.

Fetch the fixture's locked dependencies first, then use the same
profiled tools and CPU allocation as for similarity-rs.

```sh
taskset -c 0-3,8-11 python3 bench/dioxus_bench.py \
    --jobs 4 --reps 6 --zago target/profiled/bin/zago --json samples.json
jq --arg commit "$(git rev-parse HEAD)" --arg date "$(date -u +%F)" \
    --arg env 'Ryzen 7 7700 · Rust 1.101.0 · PGO zago' \
    '{date: $date, commit: $commit, env: $env} + .' samples.json \
    > dioxus.json && mv dioxus.json site/dashboard/
```

At [4067d52d0](https://github.com/mizchi/zust/commit/4067d52d0466ff415e986a230dae6eccf9887bff)
zago matched or beat Cargo on 3 of 5 steps. Both tools ran with
four jobs on a Ryzen 7 7700.

| Dioxus counter step | Cargo (ms) | zago (ms) | Cargo / zago |
| --- | ---: | ---: | ---: |
| Cold build | 21,089.44 | 35,503.49 | 0.59× |
| No change | 127.11 | 31.78 | 4.00× |
| Label edit | 356.82 | 116.21 | 3.07× |
| Initial value edit | 355.62 | 562.77 | 0.63× |
| Undo | 351.96 | 85.45 | 4.12× |

## Against rustc, every week (real crates and apps included)

The KPIs hold zustc to its own past. The `rustc ratio` workflow (`.github/workflows/rustc-ratio.yml`, weekly) holds it
to rustc: `bench/rustc_ratio.py` measures rustc's time (or size) over zustc's on the same runner, and each ratio has a
floor in [bench/rustc_ratio.txt](bench/rustc_ratio.txt) that only goes up. Besides generated code it times every edit
of the development loop on real code, zago against cargo:

- `bench/scenarios.py`: apps of `cratebench/popular` with the library they use (base64, hashbrown, rand, syn) copied
  out of the registry as a path dependency, and edited the way one edits a crate of one's own workspace;
- `bench/realworld.py`: apps on crates.io (errors, derive, async, service, and the service as a workspace with a library
  and a proc-macro crate of its own).

The [live dashboard](https://mizchi.github.io/zust/compare/) shows the most recent measurements.
The [run on 2026-12-28](https://github.com/mizchi/zust/actions/runs/52208763098) measured the standard release of
[`4067d52d`](https://github.com/mizchi/zust/commit/4067d52d) against rustc 1.101.0.
The runner had 4 logical CPUs on an Intel Xeon Platinum 8573C. The generated program and repeated edits
use medians of 3 runs. Each application has one cold build per tool.

**zustc and zago matched or beat rustc and Cargo on 147 of 147 timed paths.**
Each ratio divides rustc or Cargo time by zustc or zago time. The lowest ratio was the
async cold build at 1.052× (4,565.6 ms for zago and 4,804.7 ms for Cargo).
Small margins can change on shared runners.

The [regression check](bench/rustc_ratio.py) passed. It uses a minimum
of 10 ms for zago in the denominator when checking historical floors.
The table and dashboard use the measured times.

| Scenario | Paths | Cold | No-op | Edit app | Enable feature | Disable feature | Check | Test |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| gen1000 | 3 | 10.67× | 230.31× | — | — | — | — | — |
| deps | 5 | 1.64× | 21.00× | 5.09× | — | — | — | — |
| base64 | 14 | 2.95× | 9.51× | 4.58× | — | — | 5.02× | 7.12× |
| hashbrown | 14 | 1.69× | 11.28× | 9.07× | — | — | 3.57× | 4.58× |
| rand | 14 | 1.10× | 12.26× | 5.41× | — | — | 3.82× | 5.22× |
| syn | 14 | 1.30× | 11.37× | 4.12× | — | — | 4.13× | 7.00× |
| async | 11 | 1.05× | 13.48× | 9.48× | — | — | 7.54× | 1.28× |
| derive | 16 | 1.08× | 11.20× | 16.81× | 4.69× | 4.78× | 36.16× | 2.70× |
| errors | 11 | 1.27× | 11.40× | 13.98× | — | — | 13.87× | 4.77× |
| service | 21 | 1.11× | 14.52× | 8.12× | 4.11× | 4.02× | 9.62× | 2.69× |
| workspace | 24 | 1.06× | 14.68× | 6.55× | 3.69× | 3.68× | 4.43× | 2.32× |

The path count includes all measured operations in each scenario. The table shows selected operations.
A dash means the scenario does not exercise that operation. The [published data](site/compare/data/rustc_ratio.json)
also covers generic and non-generic body changes, signature and field edits, type errors and fixes, renames,
derive additions, build and test transitions, and changes to the workspace's own proc macro.

The [December 10 development-loop report](docs/reports/2026-12-10-01-dev-loop-bench.md) documents the earlier
100-path suite and the bottlenecks it exposed.

## Against rustc, relax and rust-analyzer (snapshots)

Measured with `python3 bench/vs_rustc.py` and `python3 cratebench/run.py` (2026-11-18, 4 cores, rustc 1.100.0; times are
medians of 3 runs). These comparisons are run by hand (they need rustc, relax and rust-analyzer side by side) and are dated. gen1000 is a generated program with 1000 functions:

| gen1000 | cold | no-op | edit one function | on disk | binary (stripped) | run |
|---|---:|---:|---:|---:|---:|---:|
| zustc | 123 ms | 18 ms | 27 ms | 766 KiB | 324 KiB | 11 ms |
| zustc `-O` | 374 ms | 68 ms | 67 ms | 1199 KiB | 341 KiB | 3 ms |
| rustc `-C incremental` | 756 ms | 197 ms | 406 ms | 10.8 MiB | 1038 KiB | 7 ms |
| rustc `-O` | 18345 ms | - | - | - | 377 KiB | 2 ms |
| **zustc vs rustc `-C incremental`** | **6.1x faster** | **11x faster** | **15x faster** | **14x smaller** | **3.2x smaller** | |

Small programs (`bench/rt`: fib, hashmap, matmul, nbody, sieve, sort, strings) and real crates (cratebench: fnv,
adler2, hex, itoa, rustc-hash, cfg-if; all six give the same output as rustc):

| | zustc vs rustc `-C incremental` (bench/rt) | zustc vs rustc (cratebench) |
|---|---:|---:|
| cold build | 2.5–4.0x faster (21–39 ms vs 71–131 ms) | 2.9–4.2x faster (22–61 ms vs 90–234 ms) |
| edit and rebuild | 12–17x faster (4–6 ms vs 63–75 ms) | 4.8–7.0x faster (11–22 ms vs 68–114 ms) |
| binary | 13–24x smaller | 93–550x smaller (8–48 KiB vs 4.4 MiB) |
| run time vs rustc `-O` | zustc 1.2–3.6x slower, zustc `-O` 1.0–2.9x slower | zustc 3.1–22x slower, zustc `-O` 0.9–9.1x |

zustc's code is close to rustc's debug build at run time, and faster than it in all seven small programs (rustc's
debug build is 3–26x slower than rustc `-O` there).

Against relax ([makepad/relax](https://github.com/makepad/relax) 3489f2d, a Rust JIT that compiles each function
when it is first called; `python3 bench/vs_relax.py`, 2026-11-18). relax runs the program while it compiles it, so the
three are compared on the time from source to the program's last output (zustc and rustc: build, then run). Every
output matches rustc `-O`:

| source to finished output | cold | no-op | edit one function | cache on disk |
|---|---:|---:|---:|---:|
| gen1000: zustc | 103 ms | 23 ms | 31 ms | 766 KiB |
| gen1000: rustc `-C incremental` | 585 ms | 173 ms | 384 ms | 10.8 MiB |
| gen1000: relax run | 1193 ms | 74 ms | 569 ms | 145 MiB |
| bench/rt (7 programs): zustc | 87–278 ms | 56–224 ms | 58–266 ms | 37–90 KiB |
| bench/rt: rustc `-C incremental` | 164–1718 ms | 141–1654 ms | 145–1615 ms | 0.1–0.9 MiB |
| bench/rt: relax run | 831–1460 ms | 106–356 ms | 168–435 ms | 136–137 MiB |
| **zustc vs relax** | **5.3–12x faster** | **1.3–3.4x faster** | **1.6–18x faster** | **1/190 (gen1000)–1/3800** |

relax's numbers include starting its runtime and loading its own std; its strength (patching edits into a running
program, keeping its state) is not measured here. On the small programs, the run itself is a large part of every
number: rustc's debug build runs slowly, so relax beats it on five of the seven after an edit.

Against blaze ([indexable-inc/blaze](https://github.com/indexable-inc/blaze) 0.20261027.0, a replacement for cargo
whose daemon keeps the workspace compiled and builds only what an edit changed), on this machine and the same
programs: each program as a cargo package for `blaze build` (dev profile, the daemon left running between builds as it
is meant to be used; cold also stops it), `python3 bench/vs_blaze.py` (2026-11-19, 4 cores, with other jobs running;
medians of 3; every output matches rustc `-O`). Memory is the peak RSS of one edit build for zustc and rustc, and what
blaze's daemon holds:

| | cold | no-op | edit one function | on disk | memory |
|---|---:|---:|---:|---:|---:|
| gen5000: zustc | 719 ms | 2 ms | 100 ms | 3.6 MiB | 37 MiB |
| gen5000: rustc `-C incremental` | 3656 ms | 829 ms | 2245 ms | 55.8 MiB | 482 MiB |
| gen5000: blaze | 9400 ms | 32 ms | 773 ms | 304 MiB | 661 MiB |
| gen1000: zustc | 214 ms | 2 ms | 34 ms | 766 KiB | 17 MiB |
| gen1000: rustc `-C incremental` | 828 ms | 202 ms | 468 ms | 10.8 MiB | 157 MiB |
| gen1000: blaze | 2834 ms | 29 ms | 218 ms | 259 MiB | 442 MiB |
| bench/rt (6 programs): zustc | 34–54 ms | 2 ms | 5–12 ms | 36–90 KiB | 13 MiB |
| bench/rt: rustc `-C incremental` | 81–203 ms | 65–126 ms | 75–168 ms | 0.1–0.9 MiB | 82–94 MiB |
| bench/rt: blaze | 1705–2311 ms | 32–60 ms | 41–74 ms | 244 MiB | 342–389 MiB |
| **zustc vs blaze** | **13–61x faster** | **15–30x faster** | **6–11x faster** | **1/83 (gen5000)–1/6900** | **1/18–1/30** |

A no-op build reads no source: like blaze's file watcher (`crates/blaze-vfs/src/watch.rs`: a file whose stat stamp
did not move is never read or hashed), zustc keeps `<output>.stamp` with the stat stamps of every file the last
successful build read, of the places `mod x;` looked, of the zustc binary and of the output, and stops when the
command line, the `ZUSTC_*` environment and every stamp are as kept (a stamp taken within 20 ms of its file's change,
or 2 s on a file system with whole-second times, is not trusted: git's racy rule, as blaze-vfs's `window_ns`).
Before it, a no-op build did the front end over the whole source with every function a cache hit (84 ms on gen5000,
against blaze's 29 ms). `ZUSTC_NO_STAMP=1` turns it off.

hashmap is left out of bench/rt's rows: blaze does not build it (`HashMap::new` reaches a thread-local static it cannot
compile yet). blaze builds real cargo projects that zustc cannot build yet (ripgrep, nushell, bun: its own
[benchmarks](https://github.com/indexable-inc/blaze/blob/main/docs/benchmarks.md) show 56 ms to rebuild ripgrep after an
edit, against cargo's 508 ms, on 16 cores of an AMD EPYC 9R45), and compiles the standard library itself, which is
most of its cold build and of its target directory here. Its way of tracking its numbers (each merge's instruction
counts against the median of the last runs, with a noise band) is what `bench/kpi_track.py` does too.

Compatibility against blaze on the same tests: rustc's tests/ui, 300 of the tests `bench/rust_ui.py` counts as
applicable of each kind (all 135 build-pass), picked with a fixed seed, each built by `blaze build` as the `src/main.rs`
of a cargo package (its `//@ edition:`, else 2015; the C helpers compiletest links linked through a build script), and
run for run-pass (`python3 bench/blaze_ui.py --per-kind 300`, 2026-11-20, blaze 0.20261027.0, zustc d9294dc; the table
is also in `bench/blaze_ui_result.md`). compile-fail is left out: blaze reports rust-analyzer's diagnostics, whose lines
this harness does not compare. blaze passes more of each kind; its front end is rust-analyzer's with rustc's trait
solver, where zustc's is its own. Most of blaze's misses here are functions its code generator does not compile yet
(`thread::spawn` reaches a writable static it has no symbol for), and a few are its own type errors:

| tests/ui kind | sample | blaze | zustc |
|---|---:|---:|---:|
| run-pass | 300 | 254 (84.7%) | 224 (74.7%) |
| check-pass | 300 | 274 (91.3%) | 245 (81.7%) |
| build-pass | 135 | 123 (91.1%) | 97 (71.9%) |

zust-analyzer against rust-analyzer and rust-glancer on zustc's own sources (40 query points,
`python3 bench/lsp_parity.py --servers zustc,rust-analyzer,rust-glancer --targets zustc`, 2026-11-18, e45ee10;
rust-glancer is github.com/rust-glancer/rust-glancer 50dd51a):

| | startup until symbols resolve | memory | references p50 | agreement (mean over the queries) |
|---|---:|---:|---:|---:|
| zust-analyzer | 113 ms | 71 MB | 10.9 ms | 99.0% |
| rust-analyzer | 6118 ms | 2060 MB | 214.0 ms | 98.9% |
| rust-glancer | 9965 ms | 1573 MB | 548.8 ms | 58.5% |

Details are in [bench/lsp_parity_result.md](bench/lsp_parity_result.md).
