# What is supported

The percentages are rustc's own UI tests that pass in that area: run-pass + check-pass + build-pass of the tests/ui
directories named in the comment next to the number (`ui:`), or compile-fail (`cf:`). They count only the tests
`bench/rust_ui.py` can ask zustc to handle (no nightly features, auxiliary crates that are proc macros or have nightly
features, special flags or targets other than Linux x86-64), so 100% does not mean every test of a directory
passes. They were measured
<!-- measured -->2026-12-24, f26556a<!-- /measured --> by CI on each push to main (bench.yml runs `bench/rust_ui.py`, then
`scripts/update_readme.py` writes them here). The totals for each kind of test are in the
[README](README.md#coverage-of-rustcs-test-suite), the subset of the language in prose is in
[docs/language.md](docs/language.md), and the [reports](docs/reports/) explain each step.

"Does not work yet" names what is missing in the area, with links to rust tests/ui tests that fail because of it.
[Failing tests by directory](#failing-tests-by-directory) lists, for every directory, why its tests fail, from the
same run.

## Overall

| | result | notes |
|---|---|---|
| tests/ui | [table in the README](README.md#coverage-of-rustcs-test-suite) | |
| real crates | fnv, adler2, hex, itoa, rustc-hash and cfg-if build and give the same output (6 / 6) | |
| crates.io's top crates, by category | [CRATES_SUPPORT.md](CRATES_SUPPORT.md) and the [dashboard](https://mizchi.github.io/zust/crates/) | written by CI from `cratebench/survey/survey.py` |
| zust-analyzer against rust-analyzer | 99.0% agreement on zustc's own sources (rust-analyzer: 98.9%) | a snapshot measured by hand (2026-11-18), not by CI: [PERFORMANCE.md](PERFORMANCE.md#against-rustc-relax-and-rust-analyzer-snapshots) |

## Language

| area | pass tests | compile-fail | does not work yet |
|---|---:|---:|---|
| numbers, arithmetic, overflow checks | <!-- ui:numbers-arithmetic -->100.0% (29 / 29) | <!-- cf:numbers-arithmetic -->100.0% (3 / 3) | |
| `for` / `while` / `loop`, labels | <!-- ui:for-loop-while,loops,label -->100.0% (60 / 60) | <!-- cf:for-loop-while,loops,label -->100.0% (44 / 44) | |
| enums, `#[repr(u8)]`, auto-sized tags | <!-- ui:enum,enum-discriminant -->97.9% (47 / 48) | <!-- cf:enum,enum-discriminant -->100.0% (33 / 33) | niche layouts: `Option<&T>` and nested `Option`s take a tag of their own ([issue-32498](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/generics/issue-32498.rs), [enum-layout-optimization](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/structs-enums/enum-layout-optimization.rs)) |
| `cfg` | <!-- ui:cfg -->100.0% (20 / 20) | <!-- cf:cfg -->100.0% (15 / 15) | |
| bindings, patterns, slice patterns, or-patterns (also with guards) | <!-- ui:binding,pattern,or-patterns -->100.0% (188 / 188) | <!-- cf:binding,pattern,or-patterns -->99.5% (201 / 202) | |
| `match` | <!-- ui:match -->100.0% (41 / 41) | <!-- cf:match -->100.0% (46 / 46) | |
| name resolution | <!-- ui:resolve -->100.0% (39 / 39) | <!-- cf:resolve -->99.0% (205 / 207) | a `::name` path in edition 2018 is a crate's even beside a module of that name (`mod std` and `use ::std::io`) ([uniform-paths/basic](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/uniform-paths/basic.rs)) |
| imports, `use` | <!-- ui:imports -->100.0% (108 / 108) | <!-- cf:imports -->100.0% (155 / 155) | |
| statics: ints, floats, raw pointers, fn pointers, `const fn` calls | <!-- ui:statics -->100.0% (26 / 26) | <!-- cf:statics -->100.0% (18 / 18) | |
| structs, `..base` (field by field) | <!-- ui:structs,structs-enums -->100.0% (100 / 100) | <!-- cf:structs,structs-enums -->100.0% (68 / 68) | |
| parser | <!-- ui:parser -->100.0% (99 / 99) | <!-- cf:parser -->99.6% (751 / 754) | |
| closures (capture, `Fn` traits, `move`; with no captures also as fn pointers) | <!-- ui:closures,unboxed-closures,functions-closures -->100.0% (196 / 196) | <!-- cf:closures,unboxed-closures,functions-closures -->99.3% (142 / 143) | moving a captured value out of a closure; a closure's return type that only its uses tell |
| derives: `Debug`, `Clone`, `Copy`, `PartialEq`/`Eq`, `PartialOrd`/`Ord`, `Hash`, `Default` | <!-- ui:derives,deriving -->100.0% (45 / 45) | <!-- cf:derives,deriving -->100.0% (45 / 45) | |
| associated types | <!-- ui:associated-types -->100.0% (144 / 144) | <!-- cf:associated-types -->100.0% (114 / 114) | |
| generics | <!-- ui:generics -->100.0% (44 / 44) | <!-- cf:generics -->100.0% (55 / 55) | a type parameter known only from the expected type is not inferred. An integer literal for `T: Foo` takes the one integer type that implements Foo |
| consts | <!-- ui:consts -->100.0% (279 / 279) | <!-- cf:consts -->100.0% (246 / 246) | heap values, generic `const fn`; a const of a generic impl (`const C: Option<T> = None`) takes its type at each use |
| drop | <!-- ui:drop -->100.0% (71 / 71) | <!-- cf:drop -->100.0% (13 / 13) | drops during unwinding ([drop-trait-enum](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/drop/drop-trait-enum.rs)); a `Vec` drops its elements last to first; a plain block that is another block's tail drops its tail's temporaries at its own end (before edition 2024) |
| traits | <!-- ui:traits -->99.6% (251 / 252) | <!-- cf:traits -->99.2% (245 / 247) | a type argument taken from the one impl a `dyn` coercion selects ([infer-struct-with-trait-object](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/typeck/infer-struct-with-trait-object.rs)); overlap with std's own impls is not checked ([issue #2](https://github.com/mizchi/zust/issues/2)) |
| `macro_rules!` | <!-- ui:macros -->99.4% (158 / 159) | <!-- cf:macros -->99.4% (177 / 178) | doc comments matched as `#[doc = ..]` attributes ([macro-doc-raw-str-hashes](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/macros/macro-doc-raw-str-hashes.rs)); hygiene beyond `let`, labels and arm bindings; not every fragment kind |
| unions | <!-- ui:union -->100.0% (27 / 27) | <!-- cf:union -->100.0% (30 / 30) | `union` as a name ([union-backcomp](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/union/union-backcomp.rs)); derives of unions ([union-derive-rpass](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/union/union-derive-rpass.rs)) |
| const generics | <!-- ui:const-generics -->100.0% (105 / 105) | <!-- cf:const-generics -->100.0% (130 / 130) | `generic_const_exprs`; `type_name` of a const generic instance ([const-generic-type_name](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/const-generics/const-generic-type_name.rs)) |
| generic associated types | <!-- ui:generic-associated-types -->100.0% (45 / 45) | <!-- cf:generic-associated-types -->98.4% (62 / 63) | |
| casts | <!-- ui:cast -->100.0% (29 / 29) | <!-- cf:cast -->100.0% (48 / 48) | `as _` / `as *const _` take the source or expected type; a pointer of unknown kind is E0641 |
| `impl Trait` | <!-- ui:impl-trait -->99.2% (120 / 121) | <!-- cf:impl-trait -->100.0% (166 / 166) | type alias `impl Trait` (TAIT). Return position works, also nested (`-> Option<impl Debug>`), in trait methods and generic fns (typed per instance) |
| layout | <!-- ui:packed,layout -->100.0% (32 / 32) | <!-- cf:packed,layout -->95.0% (19 / 20) | no niche optimization (see enums) |

Also supported, with no directory of their own: type aliases and paths (`impl foo::Point`) as impl self types,
discriminants from constants and earlier variants, where clauses on concrete types; GAT bindings, `dyn for<'a> Fn`,
2015 anonymous parameters, raw lifetimes `'r#a`, half-open range patterns, shebangs, Unicode white space;
`macro_rules!` fragments matched by kind (`ident`, `literal`, `lifetime`, `vis`); methods of `impl Tr for Box<S>`,
`..b` / `..=b` / `..` values; qualified paths (`<T as Tr>::C`, `<() as Tr>::f()`, associated functions through a type
alias); let chains, also in match guards; inline `const { .. }`, `&raw const` / `&raw mut`.

## Checks (compile-fail)

| check | compile-fail | does not work yet |
|---|---:|---|
| borrow checking: moves, conflicting loans, escapes, mutability ([report 08](docs/reports/2026-11-18-08-borrow-checking.md)) | borrowck <!-- cf:borrowck -->99.7% (354 / 355) | |
| type errors, missing items, generics declarations (E0403, E0207, E0392, E0072 ..) | typeck <!-- cf:typeck -->99.5% (198 / 199), structs <!-- cf:structs -->100.0% (51 / 51) | |
| region errors against signatures ("lifetime may not live long enough", E0621, E0597, E0716, E0515, E0309, E0310, ..; [issue #1](https://github.com/mizchi/zust/issues/1)) | regions <!-- cf:regions -->100.0% (117 / 117), lifetimes <!-- cf:lifetimes -->99.2% (128 / 129) | what a closure's body requires of its fn; higher-ranked trait selection; the requirements of the impl a coercion selects; the prelude's iterators (their types hold no lifetimes) |
| unsafe operations outside `unsafe` (E0133): calls to `unsafe fn` and extern fns, raw pointer derefs, `static mut`, union field reads | — | inside closures or consts; the `unsafe_op_in_unsafe_fn` lint |
| non-exhaustive `match` (E0004): bool, unit, enums, structs and tuples, nested and with or-patterns | — | integer and slice patterns, and types left generic |
| impl methods against the trait's declaration: parameter count (E0050), kind of receiver (E0053) | — | |
| unreachable match arms under `#![deny(unreachable_patterns)]`; array patterns of the wrong length (E0527, E0528) | — | |
| coherence, bounds of blanket impls, dyn compatibility (E0038), the bindings of `dyn Tr<A = T>` against the associated type's bounds | — | done only when T is a primitive, `str` or a struct name |
| lints and warnings | lint <!-- cf:lint -->100.0% (212 / 212) | most lints are not implemented |
| editions | — | 2015-only errors |

## Runtime and std

| area | pass tests | does not work yet |
|---|---:|---|
| the prelude (zustc's own small std; the list is below the table) | — | `std::panic::Location::caller` ([tracked-trait-obj](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/rfcs/rfc-2091-track-caller/tracked-trait-obj.rs)); `type_name` gives the type's short name, not its path ([type-name-intrinsic-usage-61894](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/typeck/type-name-intrinsic-usage-61894.rs)); `thread::park_timeout` ([park-timeout-wakeup-59020](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/std/park-timeout-wakeup-59020.rs)) |
| async / await | <!-- ui:async-await -->96.0% (121 / 126) | an `async fn` runs at once and returns its value: it is not lowered to a state machine that `poll`s, and there is no executor or real `Waker`. Futures implemented and polled by hand work |
| threads | <!-- ui:threads-sendsync -->100.0% (58 / 58) | `thread::scope`; poisoning (a panic does not unwind). OS threads (pthreads) run in parallel: atomic `Arc` and atomics, `Mutex` / `Condvar` / `RwLock` / `Once` / `OnceLock` / `park` on futexes, `mpsc`, `thread_local!` per thread, `thread::Builder` |
| iterators | <!-- ui:iterators -->100.0% (18 / 18) | `iter::empty()` cannot infer its item from the target |
| FFI | <!-- ui:abi -->95.7% (45 / 47) | structs by value, other ABIs; scalars only |
| panics | <!-- ui:panics -->100.0% (9 / 9) | a panic aborts: no unwinding, `catch_unwind` ([catch-unwind-bang](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/panics/catch-unwind-bang.rs)), `set_hook` ([panic-handler-chain](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/panics/panic-handler-chain.rs)) |

The prelude has `Option`/`Result`, `Vec`, `String`, `HashMap`/`HashSet`, `BTreeMap`/`BTreeSet`, `VecDeque`,
`BinaryHeap`, `Rc`/`Arc`, `Cell`/`RefCell`, `Mutex`, `OnceLock`, `ManuallyDrop`, `Duration`, `AtomicPtr`, `RangeTo` /
`RangeFull` as types, `Fuse`, `iter::Empty`, `NonNull`, `Pin` (a plain pointer: `Pin::new`, `get_mut`, `into_inner`,
deref), `std::task` (`Poll`, `Context`, `Waker::noop`) and the `Future` trait for futures implemented and polled by
hand, `UnsafeCell`, `PhantomData`, atomics, `mpsc`, `mem::*`, `ptr::{read, write, drop_in_place, null}`,
`iter::{repeat, once, empty, repeat_with, successors, from_fn}`, `reverse` / `fill` / `rotate_left` / `rotate_right` on arrays
and slices, `Vec::from` / `.into()` of an array, a slice, a `&str` or a String (not yet of a `Box<[T]>`, a `VecDeque`
or a `BinaryHeap`), formatting, stdin/stdout/fs/env/process basics.

## What is next

| work | state | cost |
|---|---|---|
| type parameters | `let v: Vec<Box<_>> = ..` (holes in an annotation) and generic fns passed as values (`.map(drop)`, `.map(Result::unwrap)`) infer; `iter::empty().collect()`, `let f = id;` and const parameters inferred from patterns do not (~35 tests) | known approach, small |
| items inside blocks | `mod`, `trait`, `impl`, `type`, `union` and `pub` items in a fn body move out, and so do items a macro expands to in statement position; from a macro in expression position not yet (~12 tests) | known approach, small |
| builtin macros | `module_path!`, `file!`, other forms of `include!`, `asm!` (~8 tests). `offset_of!`, `addr_of!` / `addr_of_mut!`, `try!`, `stringify!`, `concat!`, `line!`, `column!`, `env!`, `option_env!`, `assert_matches!`, `format_args!` and `include!` of a literal path work | known approach, small |
| `Pin` | `pin!` (of a future or a `!Unpin` value), `Pin<&T>` / `Pin<&mut T>`, `Box::pin(fut)`, `Pin<Box<dyn Future<Output = T>>>`, `self: Pin<&mut Self>` and `self: Box<Self>` receivers work | known approach, small |
| dyn compatibility (E0038), generic argument counts of traits | | known approach, small |
| closures that capture `&mut` are not `Copy` | | known approach, small |
| coherence and bounds of blanket impls | | `check` time, LSP |
| field-precise closure captures in codegen | | binary size |
| a larger prelude | the prelude, ~31k lines, is scanned on every build | no-op build and cache size |
| futures: lifetimes and a type per async block, `Send` / `Sync` from what they capture | `.await` suspends on a stack of its own ([#1362](https://github.com/mizchi/zust/pull/1362)), except on wasm; `NonNull<dyn Future>` and `&mut dyn Future` are not supported ([docs/language.md](docs/language.md)) | |
| unwinding: `catch_unwind`, panic hooks | ~22 tests | landing pads: build time and binary size |
| FFI: structs by value, other ABIs | ~27 tests | |
| a full trait solver: specialization, auto traits through `dyn` / `async`, higher-ranked bounds | | |
| inline asm | | |
| proc macros | dependencies run: by default, in Linux x86-64 debug builds zustc builds each proc-macro crate and runs it as a worker ([#1519](https://github.com/mizchi/zust/pull/1519)); release builds, other hosts and builds with `ZUST_STORE` have rustc build it as a dylib for the toolchain's proc-macro server (`rust-analyzer-proc-macro-srv`), where the server is found, and `--proc-macro-compiler` picks one ([issue #29](https://github.com/mizchi/zust/issues/29), [docs/zago.md](docs/zago.md#proc-macro-dependencies)). tests/ui's `proc-macro` tests still fail ([below](#failing-tests-by-directory)) | |

Region checking against signatures is measured in each of its PRs, with the KPIs before and after in
[issue #1](https://github.com/mizchi/zust/issues/1). SIMD is done in part ([tests/simd/README.md](tests/simd/README.md),
[issue #30](https://github.com/mizchi/zust/issues/30)).

## Failing tests by directory

Generated from `bench/rust_ui.py --reasons`: for each tests/ui directory with three failing tests or more (most first),
the most common reasons its tests fail, with the names and numbers in a message replaced by `…` and `N`. **kind** is
the test's kind (run, check, build, fail for compile-fail), with "wrong line" for a compile-fail test whose error is
at no annotated line. Each reason links to some of the tests.

<!-- auto:failures -->
<details><summary><code>c-variadic</code>: 6 failing (pass tests 2 / 8 · compile-fail 10 / 10)</summary>

| kind | reason | tests | examples |
|---|---|---:|---|
| run | no method `…` on type `…` | 3 | [inherent-method.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/c-variadic/inherent-method.rs), [trait-method.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/c-variadic/trait-method.rs), [valid.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/c-variadic/valid.rs) |
| run | macro `…` is not supported | 1 | [naked.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/c-variadic/naked.rs) |
| run | this function takes N argument but N arguments were supplied (E0061) | 1 | [copy.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/c-variadic/copy.rs) |
| run | this function takes N arguments but N arguments were supplied (E0061) | 1 | [same-program-multiple-abis-x86_64.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/c-variadic/same-program-multiple-abis-x86_64.rs) |

</details>

<details><summary><code>async-await</code>: 5 failing (pass tests 121 / 126 · compile-fail 167 / 167)</summary>

| kind | reason | tests | examples |
|---|---|---:|---|
| run | run: panicked: assertion `…` failed | 3 | [async-fn-size-moved-locals.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/async-await/async-fn-size-moved-locals.rs), [async-fn-size-uninit-locals.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/async-await/async-fn-size-uninit-locals.rs), [async-fn-size.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/async-await/async-fn-size.rs) |
| check | cannot infer the return type of this closure; annotate it (`…`) | 1 | [issue-105501.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/async-await/issue-105501.rs) |
| run | run: panicked: expected: > | 1 | [future-sizes/future-as-arg.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/async-await/future-sizes/future-as-arg.rs) |

</details>

<details><summary><code>higher-ranked</code>: 4 failing (pass tests 51 / 51 · compile-fail 41 / 45)</summary>

| kind | reason | tests | examples |
|---|---|---:|---|
| fail | accepted: no error reported | 1 | [trait-bounds/normalize-under-binder/issue-62529-3.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/higher-ranked/trait-bounds/normalize-under-binder/issue-62529-3.rs) |
| fail, wrong line | cannot infer the type of this closure parameter; add a type annotation | 1 | [trait-bounds/hrtb-doesnt-borrow-self-1.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/higher-ranked/trait-bounds/hrtb-doesnt-borrow-self-1.rs) |
| fail, wrong line | cannot infer type parameter `…` | 1 | [trait-bounds/issue-62203-hrtb-ice.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/higher-ranked/trait-bounds/issue-62203-hrtb-ice.rs) |
| fail, wrong line | mismatched types: expected `…`, found `…` | 1 | [hrtb-associated-type-leak-check-55731.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/higher-ranked/hrtb-associated-type-leak-check-55731.rs) |

</details>

<details><summary><code>parser</code>: 3 failing (pass tests 99 / 99 · compile-fail 751 / 754)</summary>

| kind | reason | tests | examples |
|---|---|---:|---|
| fail, wrong line | circular modules: src/main.rs -> src/circular_modules_hello.rs -> src/main.rs | 1 | [circular_modules_main.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/parser/circular_modules_main.rs) |
| fail, wrong line | circular modules: src/recursive.rs -> src/recursive.rs | 1 | [issues/circular-module-with-doc-comment-issue-97589/circular-module-with-doc-comment-issue-97589.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/parser/issues/circular-module-with-doc-comment-issue-97589/circular-module-with-doc-comment-issue-97589.rs) |
| fail, wrong line | expected `…` (found `…`) | 1 | [recover/recover-pat-range-macro-span-overlap.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/parser/recover/recover-pat-range-macro-span-overlap.rs) |

</details>

<details><summary><code>traits</code>: 3 failing (pass tests 251 / 252 · compile-fail 245 / 247)</summary>

| kind | reason | tests | examples |
|---|---|---:|---|
| fail | accepted: no error reported | 2 | [cycle-cache-err-60010.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/traits/cycle-cache-err-60010.rs), [trivial-const-with-impossible-bounds.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/traits/trivial-const-with-impossible-bounds.rs) |
| build | cannot infer the type of this closure parameter; add a type annotation | 1 | [pred-known-to-hold-modulo-regions-unsized-tail.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/traits/pred-known-to-hold-modulo-regions-unsized-tail.rs) |

</details>
<!-- /auto:failures -->
