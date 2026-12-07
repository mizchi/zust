# The Build-My-Own-rustc Challenge

Talk notes. The crate survey uses `7d24baa` from 2026-12-07 and the UI results use `fdaff629` from the same day. Each performance result includes its measurement conditions.

> I wanted faster Rust builds after edits, so I wrote a compiler for myself. It can now compile itself and build 229 of the 273 configurations in our survey of popular crates. Then I ran into a new problem. I had to keep deciding what to fix next before I could actually use it in place of rustc.

## Why I started and what the prototype could do

The first version, `exrustc`, compiled a subset of Rust for development builds with Cranelift. It regenerated machine code only for changed functions and skipped linking if the object file was identical. I tracked rebuild time, peak memory, cache size, and binary size. From the start, I built samples with both compilers, compared their output, and capped binary size. [Early README](https://github.com/mizchi/zust/blob/1c6db3178/README.md) · [Notes on blaze, relax, and wild](2026-11-14-01-blaze-relax-wild-survey.md)

On November 15 it compiled its own lexer. On November 16 it rebuilt itself and produced the same artifact. I added rustc's `tests/ui` on November 18 and started tracking popular crates from crates.io on November 26 (UTC). Linux x86-64 is the main target. `zago` builds Cargo packages. [Self-hosting commit](https://github.com/mizchi/zust/commit/9275b8d36) · [Adopting the UI tests](2026-11-18-07-rustc-ui-tests.md) · [How zago works](../zago.md)

## Where we are. The crate build rate rose from 13.9% to 83.9%

| Date (UTC) | Successful builds | Success rate |
| --- | ---: | ---: |
| 11/26, first run | 38 / 273 | 13.9% |
| 11/29 | 59 / 273 | 21.6% |
| 12/02 | 105 / 273 | 38.5% |
| 12/05 | 144 / 273 | 52.7% |
| 12/06 | 204 / 273 | 74.7% |
| 12/07 05:38 (`64ed848`) | 220 / 273 | 80.6% |
| 12/07 10:12 (`18a8fc6`) | 228 / 273 | 83.5% |
| 12/07 10:39 (`7d24baa`) | **229 / 273** | **83.9%** |

Another 191 configurations built over roughly 11 days. `serde`, `serde_json`, `syn`, `regex`, and `anyhow` are among the successful crates. Of the 44 remaining configurations, 31 have diagnostics in the crate itself and 13 stop in a dependency. Weighted by downloads, the build success rate is 87.0%. [Survey totals](https://github.com/mizchi/zust/blob/d75f191da/CRATES_SUPPORT.md#summary) · [Measurement history](../../cratebench/survey/history.tsv)

The survey generates a small library with one popular crate as its only direct dependency and uses `zago build` on the full dependency graph with the chosen features. The 273 configurations were surveyed on Linux x86-64, excluding 19 host proc-macro crates and 24 crates for other platforms. Running a crate's own tests is a separate measurement. The feature selection for one `derive_more` configuration changed during this period. [Crate dashboard](https://mizchi.github.io/zust/crates/) · [Survey method](../../cratebench/survey/README.md) · [Feature selection change](https://github.com/mizchi/zust/commit/3982004fc)

### Three difficult crates

| Crate | What makes it difficult |
| --- | --- |
| `clap` | `clap_builder` has 47 diagnostics. In the survey, getting this dependency to build would move three configurations forward, `clap`, `clap[derive]`, and `clap_builder`. |
| `reqwest` | It stops while building dependencies. For example, `hyper` builds in its standalone survey configuration, but it stops at `trace!` with the features `reqwest` requests. |
| `tokio` | The default configuration builds. With `full`, it has 14 diagnostics. The current `async` implementation runs the body to completion on its first `poll`, so suspending and resuming at `.await` remains work after the build succeeds. |

[Results by crate](../../CRATES_SUPPORT.md#all-crates) · [Priorities by dependency](../../CRATES_SUPPORT.md#packages-with-errors) · [Current async behavior](../language.md#not-supported)

## Proc macros. What do Cargo and rustc have to wait for?

Adding `#[derive(Serialize)]` runs the Rust code in `serde_derive` during compilation. Cargo builds a crate with `[lib] proc-macro = true` and its dependencies for the host where rustc runs. A normal rustc invocation loads the resulting dynamic library into the compiler process. [Rust Reference](https://doc.rust-lang.org/reference/procedural-macros.html) · [rustc's loader](https://doc.rust-lang.org/nightly/nightly-rustc/src/rustc_metadata/host_dylib.rs.html)

A macro receives a `proc_macro::TokenStream` and returns tokens, which rustc incorporates into the syntax tree. A derive adds items such as `impl` blocks alongside the original type definition. An attribute macro receives the attribute arguments and the item and replaces the item. A function-like macro processes the input to `m!(...)`. Macros in the result are resolved and expanded in turn. [Macro expansion in rustc](https://rustc-dev-guide.rust-lang.org/macro-expansion.html)

Time goes into three parts of the build.

| Where the build waits | What contributes to the time |
| --- | --- |
| Building for the host | With an empty cache, Cargo builds dependencies such as `syn` and `quote` and links the macro so it can run. Crates that need the expansion wait for it. Even `cargo check` needs the host machine code to expand the macros. With Cargo feature resolver v2 or later, different features for the same crate as a regular dependency and as a host dependency can result in two builds. |
| Running the macro | The macro reads input and constructs output on each invocation. It might parse with `syn` and build output tokens with `quote!`. Time depends on how many times the macro runs and how much work it does each time. |
| Processing the generated code | Generated `impl` blocks and functions go through type checking and any necessary code generation as part of the calling crate. The size of the output and the complexity of its types can make this expensive even if the macro runs quickly. |

`cargo build --timings` shows which host libraries finish before the crates that use them start. Measuring the macro functions themselves takes separate instrumentation. [Cargo timings](https://doc.rust-lang.org/cargo/reference/timings.html) · [Feature resolver](https://doc.rust-lang.org/cargo/reference/resolver.html#feature-resolver-version-2)

### Can zust build the host code itself?

By default, zago builds the host libraries with rustc. zustc sends the tokens to the toolchain's `rust-analyzer-proc-macro-srv`, which loads the dynamic library and runs the macro. Expansions are cached at crate granularity. A first build with serde derives, `thiserror`, and a C build script took **8.3–9.1 seconds**. Reusing a `ZUST_STORE` populated by another project cut it to **2.8–3.1 seconds**, with build scripts accounting for most of the remaining time. Both figures measure the entire build. [The default zago path](../zago.md#proc-macro-dependencies) · [Shared-store measurements](2026-12-06-02-shared-store-design.md#decided-and-done)

The experiment selects one dependency with `--experimental-proc-macro <package>`. zustc builds its derive and host dependencies into a native worker and reuses that process for expansions. It uses the fallback implementation of `proc-macro2` and transfers tokens as text. In Colima on Linux x86-64, an empty-target build of a test derive using `syn` and `quote` went **from 8.80 to 5.84 seconds**. These are medians of three runs per path with the shared store disabled. Measuring the speed of real-world crates is separate from checking that they work. [Worker design and measurements](../zago.md#experimental-zustc-built-derive-worker)

| Real-world derive | Verified with the worker |
| --- | --- |
| `displaydoc` 0.2.7 | The unit struct and tuple struct each printed the same output as Cargo when expanded separately. If two derives in one module generate helper traits with the same name, scope resolution fails with both zago backends. |
| `thiserror` 2.0.21 | A unit struct and an enum with `#[error("invalid value {0}")]` worked. With the toolchain server disabled, the test printed `invalid value 42 / unavailable`. Interpolating a named field into the error message hits a double free inside the worker. |
| `serde_derive` and `yoke-derive` | `serde_derive` stops at trait resolution for `BTreeSet<Name>` in a `quote!` repetition. `yoke-derive` stops at a type mismatch in its host dependency `synstructure`. |

`thiserror` first stopped at a method call in `syn` through `let parser = T::parse`, then while hashing `Box<str>`. After the host build succeeded, recursive expansion of `quote::format_ident!("{}{}", prefix, index)` left both arguments referring to the same binding. A number went into an identifier and the expansion failed. Building a macro worker exercises type inference, ownership, and macro name resolution in its host dependencies. [Cases and open issues](https://github.com/mizchi/zust/issues/1268) · [Integration tests checked against Cargo](../../crates/zago/tests/zago.rs)

### Rebuilds after edits have another bottleneck

zustc is **9.6 times faster** than rustc when editing one of 1,000 generated functions. When the dependencies stay fixed and the edit is in the app, zustc takes **about 1.8 times as long** for an app using `syn` and **2.5 times as long** for one using `rand`. These app configurations do not run proc macros. Time goes into rereading and preprocessing sources to determine dependency crate interfaces. [Edit benchmarks with real crates](../../PERFORMANCE.md#against-rustc-every-week-real-crates-included) · [Dependency loading](../../crates/core/src/session/build.rs)

## How far are we from rustc compatibility?

### Four ways to pass a UI test

The zustc harness runs the `tests/ui` from rustc 1.100.0. The denominator counts eligible tests of each kind and excludes cases that need nightly-only features, auxiliary crates, or unsupported special flags. The number of eligible tests changed during early measurements, so the table gives both the passing count and rate. [UI test runner and aggregation](../../bench/rust_ui.py) · [Dashboard history](https://mizchi.github.io/zust/dashboard/data/ui.json)

| Date (UTC) | run-pass | check-pass | build-pass | compile-fail |
| --- | ---: | ---: | ---: | ---: |
| 11/18 09:07 (`fe0d84f8`) | 1,120 (46.42%) | 831 (45.99%) | 64 (47.41%) | 2,291 (31.14%) |
| 11/23 19:42 (`0398e929`) | 1,839 (77.11%) | 1,515 (83.84%) | 102 (75.56%) | 4,655 (63.26%) |
| 11/26 21:51 (`edee429d`) | 1,918 (79.82%) | 1,557 (85.88%) | 104 (77.04%) | 5,442 (73.68%) |
| 12/02 22:59 (`185ca74a`) | 2,042 (84.98%) | 1,628 (89.80%) | 109 (80.74%) | 5,711 (77.32%) |
| 12/05 22:33 (`6a98ec4a`) | 2,150 (89.47%) | 1,641 (90.51%) | 124 (91.85%) | 5,982 (80.99%) |
| 12/07 10:18 (`fdaff629`) | 2,171 (90.35%) | 1,660 (91.56%) | 125 (92.59%) | 5,995 (81.17%) |
| Eligible tests in the final row | 2,403 | 1,813 | 135 | 7,386 |

| Kind | What a pass establishes | What is difficult |
| --- | --- | --- |
| `run-pass` | The built executable exits successfully. Its output matches in tests that specify expected stdout. | `Drop` order, trait-object dispatch, and suspending and resuming `async` require execution to verify. The `thiserror` worker double free also showed up only after starting the worker. |
| `check-pass` | `zustc check` accepts a valid program. | Associated types that can only be resolved through a particular trait bound and inference of a closure's return type are difficult. A fix that accepts one call can change which impl is selected elsewhere. |
| `build-pass` | Type checking, code generation, and linking finish and produce the requested artifact. | Monomorphization, layout, ABI handling, and symbol handling all have to work. With 135 tests, a single pass moves the rate by about 0.74 percentage points. |
| `compile-fail` | The compiler rejects an invalid program and reports an error on the line marked by an annotation. Some annotations match against diagnostic text. | The compiler has to track how long borrows last and how lifetimes relate. Rejecting at a different location does not count. Regression tests cover cases that must be accepted as well as cases that must be rejected. |

The four kinds represent different test sets. The 92.59% `build-pass` rate gives no estimate of the share of Rust programs that run. `compile-fail` added 3,704 passes since its first measurement and 13 between the late December 5 run and the December 7 run. Recent progress, concrete cases that the compiler wrongly accepts, and missing diagnostics all help set priorities. [Harness pass criteria](../../bench/rust_ui.py) · [Borrow and lifetime support](../../SUPPORT.md#checks-compile-fail)

| Milestone | Remaining work we can measure |
| --- | --- |
| Build 90% of surveyed configurations | **17 more** with the current denominator of 273. Reaching 95% takes **31 more**. |
| Pass 90% of eligible `tests/ui` in every category | **653 more** `compile-fail` cases with the current denominator. |
| Use zust in place of rustc for a defined workload | Build the intended configurations, compare output, and compare which invalid programs the compilers reject. Broader substitution still depends on work such as `async` suspension and resumption, panic unwinding, the standard library, and the range of proc macros the worker can handle. |

These measurements cannot date full compatibility. One implementation, such as an `async` state machine, may resolve many cases at once. Some interactions only show up in production workloads. [Open language and runtime work](../../SUPPORT.md#what-is-next)

## Designing tests so the project can run unattended

Turn the things people check in each review into conditions that can fail CI.

- **Compare output.** Run small reproductions and real-crate examples under both compilers. When self-hosting, verify that the compiler rebuilds the same artifact. [Running tests](../../CONTRIBUTING.md#tests)
- **Protect previously passing tests.** Pin rustc's `tests/ui` and record passing tests and the minimum count in each category. `compile-fail` must reject on the annotated line. A case that happens to fail elsewhere does not count. [UI criteria and regression monitoring](../../CONTRIBUTING.md#rustcs-own-test-suite)
- **Find new failures.** Periodic fuzzing broadens the inputs and turns failures into regression tests. Known unsupported safety cases run as TODOs. If a TODO starts passing, CI fails until the marker is removed. [Fuzz workflow](../../.github/workflows/fuzz.yml) · [Safety test TODOs](../../TODO.md)

## KPI dashboards

| Dashboard | What to look at |
| --- | --- |
| [Progress over time](https://mizchi.github.io/zust/dashboard/) | Which kinds of `tests/ui` are gaining passes and which have stalled. |
| [Crate survey](https://mizchi.github.io/zust/crates/) | Build rates, blocking dependencies, and candidates for the next fixes. Updated from measurements on main. |
| [Performance benchmarks](https://mizchi.github.io/zust/dev/bench/) | Trends for cold, no-op, and edited builds, `check`, cache size, and memory. |

A PR fails CI if a KPI exceeds its cap by more than the allowed tolerance. When main measures an improvement, the cap drops. Benchmarks with generated code track changes over time, and weekly benchmarks build real crates with both compilers in the same environment. [KPI operation](../../CONTRIBUTING.md#kpis-and-open-work) · [Weekly rustc comparisons](../../PERFORMANCE.md#against-rustc-every-week-real-crates-included)

## Setting priorities as a bad PM

“Improve compatibility” gives the implementer no way to tell when to stop. The crate survey assigns the downloads of each failing configuration equally to the candidate fixes its dependency graph needs. I look at the total score and how many configurations a fix could move forward on its own. The top candidates in this snapshot are missing methods, type mismatches, and type argument inference. [How priorities are calculated](../../cratebench/survey/README.md#what-to-fix-by-importance) · [Candidate fixes](../../CRATES_SUPPORT.md#what-to-fix-by-importance)

> Choose a diagnostic in `clap_builder` that blocks `clap` today. Reduce it to a case that rustc accepts and get zustc to accept it. Then run the `clap` probe and record where it stops next.

Performance work needs the same level of detail. For “speed up proc macros,” measure a fixed `serde` and `thiserror` configuration with an empty cache, a shared cache, and an app-only edit. The initial rustc host build and the dependency preprocessing repeated after edits need different benchmarks.
