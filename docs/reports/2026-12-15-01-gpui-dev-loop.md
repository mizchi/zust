# gpui apps: the first build and the edit loop, from 10 to 3000 views

Date: 2026-12-15

How long a gpui application takes to set up and to rebuild after an edit, and how both grow with the app, with cargo
(rustc's incremental debug builds) and with zago. gpui 0.3.0 is Zed's UI framework as published on crates.io. The
edit loop of zago and cargo on smaller graphs is in [2026-12-10-01](2026-12-10-01-dev-loop-bench.md).

In short:

- **Setting up** takes about 1.5 minutes: `cargo fetch` 6 s (640 crates, 120 MB), then the first `cargo build` of
  the 443 crates in 99 s on 4 cores. The target directory is 4.4 GiB, and the debug binary 600 MB.
- **The edit loop** of a small app (10 views) is about 2 s for any edit, 55-62% of it the link. `cargo check` is
  0.4 s.
- **It grows with the crate that holds the code, not with the app.** In one crate, an edit of one view's body takes
  7 s at 1000 views (75k lines) and 26 s at 3000 (225k lines); a new field or a new view takes 26-34 s at 1000 and
  64-100 s at 3000, close to building the crate from nothing, with rustc at 9.4 GiB. Split into crates of 100 views,
  the same edits take 5-7 s at 1000 views and 10-13 s at 3000; with less debug info as well (next), 2.6-3.8 s and
  3.7-5.5 s.
- **What helps most** is less debug info (`debug = "line-tables-only"`, none for dependencies): 2.0 s becomes 1.3 s
  for the small app, the binary 600 MB becomes 116 MB, the linker's 2.7 GiB becomes 1 GiB. mold in place of rustc's
  own LLD changes little in time; it uses less memory.
- **zago checks the whole graph now, gpui and the app included, but cannot build it yet.** Four of its bugs were
  fixed on the way (below); before them, gpui was not reached. Of the 415 crates, 271 check without errors, 50 more
  have errors only in their dependencies' code (gpui among them: none in its own 104k lines), and 94 have errors (864,
  a lower bound), most in ash, x11rb-protocol and num-complex. `zago build` from nothing stops at sha1_smol, one of
  the 94, after 14 min.

## What was built

- **The graph.** `gpui = "=0.3.0"` and `gpui_platform = "=0.3.0"` with its `x11` and `wayland` features
  ([cratebench/gpui/Cargo.lock](../../cratebench/gpui/Cargo.lock): 640 packages in the lock, every platform's; cargo
  builds 443 of them for x86-64 Linux, among them wgpu and naga, x11rb, the wayland crates, zbus, ash, cosmic-text,
  resvg, and image with its codecs). gpui's own sources are 104k lines.
  - Without the two features `gpui_platform::application()` is the headless platform: the app builds and runs, but
    opens no window. The first builds here were of that graph by mistake; their numbers are not used.
  - gpui 0.3.0 needs rustc 1.98 or later: gpui-macros calls `str::trim_prefix`. The container's rustc 1.97 could not
    build it; every number is with rustc 1.100.1.
- **The apps** (`bench/gpui_gen.py N DIR`, new) have N views, one file each (73 lines). A view is a struct with
  `impl Render`: a column of divs with Tailwind-like styles, a `format!` of its state, three stateless components
  (`#[derive(IntoElement)]` + `impl RenderOnce`, gpui-macros' derive) shown with `.when(..)`, and a button whose
  `on_click(cx.listener(..))` changes the state and calls `cx.notify()`. `main` opens one window whose root view holds
  every view as an `AnyView` in a scrolling column. With `--crates K` the views are in K library crates of a
  workspace instead of modules of the binary.
- **Each build is checked.** `xvfb-run -a target/debug/gpui-app` with `BENCH_QUIT=1` draws one frame (wgpu on Mesa's
  software GL) and prints `views rendered: N`. Every app below passed it.

`python3 bench/gpui_bench.py` (new) measures the edit loop:

| scenario | the edit, then `cargo build` |
|---|---|
| cold | the first build: every crate, from an empty target directory (the 10-view app) |
| app-cold | the app's own crates built anew, every dependency built (`cargo clean -p`) |
| no-op | nothing changed |
| body | the format string in one view's `render` |
| child | an element added to one view's tree |
| field | a field added to one view's struct, set in its constructor and read in a method |
| view | a new view: a file, a `pub mod` and a `cx.new(..)` of it |
| error | a type error in one view's `render`: until the build fails |
| fix | the error taken out again |
| check | `cargo check` after a body edit |

The edited view is the one in the middle. Each edit is built, then undone and built again (not timed); each of the 3
repetitions writes another text. Times are medians of 3 (of 1 at 3000 views). Peak RSS is that of the build's largest
process. The machine: 4 cores (Intel Xeon @ 2.30 GHz), 15 GiB, rustc 1.100.1, which links with its own LLD 23.

## Setting up

| step | time | peak RSS | size |
|---|---:|---:|---:|
| `cargo fetch` into an empty `CARGO_HOME` | 6.0 s | | 640 crates: 120 MB downloaded, 991 MB unpacked |
| the first `cargo build` (every crate, the 10-view app) | 98.7 s | 2.7 GiB | target directory 4.4 GiB, binary 599 MiB |
| the same with lean debug info (below) | 77.4 s | 1.1 GiB | 2.0 GiB, binary 116 MiB |

The apt packages the build scripts probe with pkg-config are in [cratebench/gpui/README.md](../../cratebench/gpui/README.md).

## The edit loop, by size (one crate, the default dev profile)

| views | lines | app-cold | no-op | body | child | field | view | error | fix | check | binary | peak RSS |
|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| 10 | 822 | 3.22 s | 258 ms | 2.02 s | 1.91 s | 2.09 s | 2.33 s | 427 ms | 1.88 s | 362 ms | 599 MiB | 2.7 GiB |
| 100 | 7572 | 9.37 s | 245 ms | 2.34 s | 2.69 s | 3.63 s | 4.56 s | 539 ms | 2.30 s | 491 ms | 641 MiB | 2.9 GiB |
| 1000 | 75072 | 38.7 s | 251 ms | 7.05 s | 13.3 s | 25.6 s | 33.8 s | 1.83 s | 6.99 s | 1.82 s | 841 MiB | 3.9 GiB |
| 3000 | 225072 | 115.2 s | 339 ms | 25.9 s | 26.9 s | 63.7 s | 99.8 s | 5.93 s | 22.4 s | 6.09 s | 1284 MiB | 9.4 GiB |

- Up to about 100 views (8k lines) every edit is 2-5 s. 1.1-1.2 s of it is the link of the 600 MB binary, which
  every build pays (below).
- From there the time follows the size of the crate. At 1000 views a body edit is 7 s, and an edit that changes a
  type (field) or adds a module (view) costs 66-87% of building the crate from nothing. At 3000 the new view takes
  100 s, nearly the 115 s of app-cold, and the largest rustc holds 9.4 GiB; a machine with 8 GiB would swap.
- `check` and a failing build stay fast (0.4-6 s): an editor's feedback is not where the time goes.
- The no-op is 0.25-0.34 s at every size (cargo's fingerprints of 443 crates).

How much of a body edit is the link, with a script as the linker (`-C linker=`) that times the `cc` it runs (a run of
its own, so the totals differ a little from the medians above):

| app | body edit | link | share |
|---|---:|---:|---:|
| 10 views | 1.80 s | 1.11 s | 62% |
| 100 views | 2.21 s | 1.20 s | 55% |
| 1000 views, one crate | 7.56 s | 2.34 s | 31% |
| 1000 views, 10 crates | 4.49 s | 2.73 s | 61% |

(A linker given in `CARGO_TARGET_<triple>_LINKER` is in the fingerprint of every crate: setting it rebuilds all 443.)

## Splitting the views into crates

The same apps with the views in library crates of 100 views each (`--crates`):

| views | crates | app-cold | body | child | field | view | error | check | binary | peak RSS of an edit |
|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| 1000 | 1 | 38.7 s | 7.05 s | 13.3 s | 25.6 s | 33.8 s | 1.83 s | 1.82 s | 841 MiB | 3.7-3.9 GiB |
| 1000 | 10 | 35.4 s | 5.22 s | 5.07 s | 6.05 s | 7.11 s | 566 ms | 567 ms | 1090 MiB | 5.4 GiB |
| 3000 | 1 | 115.2 s | 25.9 s | 26.9 s | 63.7 s | 99.8 s | 5.93 s | 6.09 s | 1284 MiB | 5.3-9.4 GiB |
| 3000 | 30 | 97.9 s | 9.84 s | 10.9 s | 12.7 s | 13.4 s | 694 ms | 1.50 s | 2088 MiB | 10.6-10.9 GiB |

- An edit rebuilds one crate of 7.5k lines, so field and view edits are 4-5x faster at 1000 views, 5-7x at 3000.
- What is left is the link, and it grows: each crate instantiates gpui's generic element methods for itself, so the
  binary is 1.3x / 1.6x larger, and LLD holds 10.9 GiB to link the 2.1 GB of 3000 views. At 1000 views the link is
  61% of a body edit (above); at 3000 it was not timed, but less debug info, which shrinks mostly what the linker
  reads, takes the body edit from 9.8 s to 3.7 s (next section).

## Debug info and the linker

The 10-view and 1000-view apps (one crate) with three changes to the default:

| profile | cold | 10: body | 10: view | 10: peak RSS | 1000: app-cold | 1000: body | 1000: child | 1000: field | 1000: view | binary (10 / 1000) |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| default (`debug = 2`, LLD) | 98.7 s | 2.02 s | 2.33 s | 2.7 GiB | 38.7 s | 7.05 s | 13.3 s | 25.6 s | 33.8 s | 599 / 841 MiB |
| lean debug info | 77.4 s | 1.34 s | 1.46 s | 1.0 GiB | 28.2 s | 5.88 s | 7.76 s | 15.4 s | 24.5 s | 116 / 224 MiB |
| mold | 93.1 s | 2.06 s | 2.51 s | 0.7 GiB | 42.3 s | 8.37 s | 12.9 s | 22.8 s | 33.9 s | 636 / 879 MiB |
| lean debug info and mold | 70.9 s | 1.24 s | 1.46 s | 1.0 GiB | 30.6 s | 5.91 s | 8.20 s | 16.4 s | 24.8 s | 153 / 262 MiB |

Lean debug info is `[profile.dev] debug = "line-tables-only"` and `[profile.dev.package."*"] debug = false`
(backtraces keep their lines; a debugger sees no variables). mold is 2.30 (Ubuntu 24.04's), given by
`-C link-arg=-fuse-ld=mold`.

- Lean debug info makes every build faster: the small app's edit by a third, the large app's edits by 17% (body) to
  42% (child), and the cold build by 21 s. The linker needs a third of the memory.
- mold is not faster than the LLD 23 that rustc 1.100 links with by default on x86-64 Linux; it uses a quarter of
  LLD's memory on the small app. With lean debug info the two are the same.

The two together, lean debug info and crates of 100 views:

| views | crates | app-cold | no-op | body | child | field | view | error | fix | check | binary | peak RSS |
|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| 1000 | 10 | 26.4 s | 296 ms | 2.95 s | 2.55 s | 2.94 s | 3.75 s | 482 ms | 2.13 s | 560 ms | 229 MiB | 1.6 GiB |
| 3000 | 30 | 42.7 s | 277 ms | 3.68 s | 3.73 s | 4.42 s | 5.51 s | 512 ms | 3.33 s | 613 ms | 459 MiB | 2.7 GiB |

- At 3000 views (225k lines) every edit is 3.3-5.5 s, against 22-100 s in one crate with the default profile, and
  the build needs 2.7 GiB instead of 9.4. The app's crates are built anew in 43 s instead of 115.
- (A release build of zustc ran beside the first of the three repetitions at 1000 views; the medians are kept, and
  the cold build of that run, 86.7 s, is not used.)

## zago

zago does not build the app yet. On the way, four of its bugs were found and fixed:

- **A dependency's own toolchain file.** convert_case 0.10 (a build dependency of derive_more) has a
  `rust-toolchain.toml` that pins 1.83.0. zago runs rustc in each package's directory, and rustup's `rustc` proxy
  picks the toolchain from the directory, so rustup installed 1.83.0, which could not read the rlibs 1.100.1 wrote
  (E0514). Under cargo the proxy puts the toolchain's `bin` first on the PATH, so every rustc is the one cargo
  started with. zago now does the same: without `RUSTC`, it runs `<sysroot>/bin/rustc` of the rustc its own
  directory selects (`crates/zago/src/build_script.rs`).
- **A standard macro's name defined in a module.** rustc-demangle 0.1.28 defines `macro_rules! write` in `mod v0` (to
  forbid `write!` there), and lib.rs calls `write!` after `mod v0;`. zustc took the module's definition for the whole
  crate: `cannot find macro write`. A definition is now scoped as in rustc: inside its module (past it after
  `#[macro_use] mod`), after its place at the root, and the standard macro everywhere else
  (`rename_shadowed_macros` in `crates/syntax/src/macros.rs`; `tests/probe/macro_shadow_std_scope.rs` gives rustc's
  output). This put backtrace, gpui_scheduler and gpui's other crates in reach of the check.
- **A closure of several parameters as `$f:expr`.** tiny-skia 0.12 calls `blend_fn!(clear, |_, _, _, _| ..)`, and
  zustc ended the fragment at the closure's first comma: `no rules of blend_fn__zm0! matched this call`. Where an
  operand starts, a closure's `|..|` is now passed whole; `||` is passed as two tokens, so its second `|` is not
  taken for another list's start (libm's `select_once! { init: || { .. }, call: |f: Func| .. }`, which the first
  form of this fix broke). `tests/probe/macro_expr_closure_params.rs` gives rustc's output.
- **`cfg_select!` arms that are expressions.** gpui_platform 0.3 picks the platform with `cfg_select! { target_os =
  "macos" => Rc::new(..), .. }`, arms without braces, which rustc 1.100 takes and zustc did not (`no rules of
  cfg_select! matched this call`). An arm is now `pred => { .. }` or `pred => expr,`, and an expression of more than
  one token stays one expression: `2 * cfg_select! { _ => 1 + 2 }` is 6, as in rustc (`expand_select` in
  `crates/syntax/src/cfg.rs`; `tests/probe/cfg_select_expr_arms.rs`).

A panic in the type checker (`Option<..>` without a `Some` variant, `p4_methods.rs`) stopped one `zago check` of the
whole graph; it is an error now. It did not happen again in the later runs.

`zago check` of the 10-view app, after the four fixes (27 min beside the workspace's tests; the run before the last
fix, which did not reach gpui_platform and the app, took 18 min on its own, 1.2 cores on average. `cargo check` of
the same graph, its build scripts and proc macros built, takes 49 s):

| crates | |
|---:|---|
| 415 | in the graph, and the app (zago builds several versions of some crates: skrifa, read-fonts, fontdb, harfrust) |
| 0 | not checked. Before the fixes: 6 (tiny-skia could not be expanded, and resvg, gpui, gpui_renderer_wgpu, gpui_platform_linux, gpui_platform and the app need it) |
| 271 | no errors |
| 94 | errors: 864, a lower bound (zustc checks a function only up to its first error) |
| 50 | errors only in the code of their dependencies, already reported for those (zago shows an error once): none in their own sources. gpui, its platform and renderer crates, the app, tiny-skia, resvg, cosmic-text, wgpu, wgpu-core, wgpu-hal and the wayland crates are among them |

So no error is in gpui's own 104k lines: what zustc's checker stops at is below gpui. The four crates of
gpui's own workspace that have errors have one or two each: gpui_scheduler (`cannot find type Drain`, in slab),
gpui_util (`no method as_array on type [u8]`), http_client (`cannot infer type parameter K`, twice) and sum_tree (a
borrow error).

Where the errors are:

| crate | errors | most of them |
|---|---:|---|
| x11rb-protocol | 304 | mismatched types (300), in its generated enums |
| ash | 184 | `a pointer to an extern fn that takes or returns a struct by value is not supported` (171): Vulkan's function tables |
| num-complex | 82 | `cannot find value .. (unsupported path)` (70), from its macros (`usize::new`) |
| jiff | 38 | `the trait bound StdFmtWrite<&mut Formatter>: fmt::Write is not satisfied` (20) |
| accesskit_consumer | 26 | lifetime and borrow errors (21) |
| zbus_utils, zvariant_utils | 31 | `format argument must be a string literal` |
| 87 more | 199 | |

By kind: mismatched types 382 (28 crates), extern fn pointers with struct arguments 171 (1), unsupported paths 79 (7),
unsatisfied trait bounds 29 (6), missing methods 28 (18; `as_array` on `[u8]` in gpui_util, `make_ascii_lowercase` on
`[u8]` in smol_str), unsupported SIMD intrinsics 7 (3: aes, moxcms, pathfinder_simd). The crate survey
([CRATES_SUPPORT.md](../../CRATES_SUPPORT.md)) builds 272 of crates.io's 273 top crates, but a GUI stack reaches
far past them: generated FFI (ash, x11rb), color management (moxcms), text shaping and fonts (harfrust, skrifa),
images.

`zago build` of the 10-view app from an empty target directory (`python3 bench/gpui_bench.py --tools zago --cold
--sizes 10`) fails after 843 s at sha1_smol, one of the 94 (`no method named eq found for (u32, &[u8])`), with zago
at 4.7 GiB and a target directory of 1.7 GiB. Before the fixes it failed at tiny-skia's expansion after 306 s. The
edit loop with zago cannot be timed until the graph builds.

## What is left

- zago: the 94 crates above, from the ones that hold back the most (ash's extern fn pointers, x11rb-protocol's
  generated enums, num-complex's paths), until the whole graph checks; then the build. The list, by error, is
  mizchi/zust#2066.
- The edit loop of a large gpui app under cargo is dominated by two things zust is meant to remove: rebuilding the
  whole crate after an edit of a type, and linking a binary of 0.6-2 GB. Once zago builds gpui, this benchmark
  (`python3 bench/gpui_bench.py --tools cargo,zago`) shows how far it gets.
