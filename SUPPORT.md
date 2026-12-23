# What is supported

The percentages are rustc's own UI tests that pass in that area: run-pass + check-pass + build-pass of the tests/ui
directories named in the comment next to the number (`ui:`), or compile-fail (`cf:`). They count only the tests
`bench/rust_ui.py` can ask zustc to handle (no nightly features, auxiliary crates that are proc macros or have nightly
features, special flags or targets other than Linux x86-64), so 100% does not mean every test of a directory
passes. They were measured
<!-- measured -->2026-12-23, 6225f79<!-- /measured --> by CI on each push to main (bench.yml runs `bench/rust_ui.py`, then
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
| bindings, patterns, slice patterns, or-patterns (also with guards) | <!-- ui:binding,pattern,or-patterns -->99.5% (187 / 188) | <!-- cf:binding,pattern,or-patterns -->99.5% (201 / 202) | |
| `match` | <!-- ui:match -->100.0% (41 / 41) | <!-- cf:match -->100.0% (46 / 46) | |
| name resolution | <!-- ui:resolve -->97.4% (38 / 39) | <!-- cf:resolve -->99.0% (205 / 207) | a `::name` path in edition 2018 is a crate's even beside a module of that name (`mod std` and `use ::std::io`) ([uniform-paths/basic](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/uniform-paths/basic.rs)) |
| imports, `use` | <!-- ui:imports -->99.1% (107 / 108) | <!-- cf:imports -->100.0% (155 / 155) | |
| statics: ints, floats, raw pointers, fn pointers, `const fn` calls | <!-- ui:statics -->100.0% (26 / 26) | <!-- cf:statics -->100.0% (18 / 18) | |
| structs, `..base` (field by field) | <!-- ui:structs,structs-enums -->100.0% (100 / 100) | <!-- cf:structs,structs-enums -->100.0% (68 / 68) | |
| parser | <!-- ui:parser -->100.0% (99 / 99) | <!-- cf:parser -->99.6% (751 / 754) | |
| closures (capture, `Fn` traits, `move`; with no captures also as fn pointers) | <!-- ui:closures,unboxed-closures,functions-closures -->99.5% (195 / 196) | <!-- cf:closures,unboxed-closures,functions-closures -->98.6% (141 / 143) | moving a captured value out of a closure; a closure's return type that only its uses tell |
| derives: `Debug`, `Clone`, `Copy`, `PartialEq`/`Eq`, `PartialOrd`/`Ord`, `Hash`, `Default` | <!-- ui:derives,deriving -->100.0% (45 / 45) | <!-- cf:derives,deriving -->100.0% (45 / 45) | |
| associated types | <!-- ui:associated-types -->100.0% (144 / 144) | <!-- cf:associated-types -->99.1% (113 / 114) | |
| generics | <!-- ui:generics -->95.5% (42 / 44) | <!-- cf:generics -->100.0% (55 / 55) | a type parameter known only from the expected type is not inferred. An integer literal for `T: Foo` takes the one integer type that implements Foo |
| consts | <!-- ui:consts -->98.6% (275 / 279) | <!-- cf:consts -->99.2% (244 / 246) | heap values, generic `const fn`; a const of a generic impl (`const C: Option<T> = None`) takes its type at each use |
| drop | <!-- ui:drop -->91.5% (65 / 71) | <!-- cf:drop -->100.0% (13 / 13) | drops during unwinding ([drop-trait-enum](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/drop/drop-trait-enum.rs)); a `Vec` drops its elements last to first; a plain block that is another block's tail drops its tail's temporaries at its own end (before edition 2024) |
| traits | <!-- ui:traits -->97.2% (245 / 252) | <!-- cf:traits -->96.0% (237 / 247) | a type argument taken from the one impl a `dyn` coercion selects ([infer-struct-with-trait-object](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/typeck/infer-struct-with-trait-object.rs)); overlap with std's own impls is not checked ([issue #2](https://github.com/mizchi/zust/issues/2)) |
| `macro_rules!` | <!-- ui:macros -->99.4% (158 / 159) | <!-- cf:macros -->99.4% (177 / 178) | doc comments matched as `#[doc = ..]` attributes ([macro-doc-raw-str-hashes](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/macros/macro-doc-raw-str-hashes.rs)); hygiene beyond `let`, labels and arm bindings; not every fragment kind |
| unions | <!-- ui:union -->100.0% (27 / 27) | <!-- cf:union -->96.7% (29 / 30) | `union` as a name ([union-backcomp](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/union/union-backcomp.rs)); derives of unions ([union-derive-rpass](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/union/union-derive-rpass.rs)) |
| const generics | <!-- ui:const-generics -->99.0% (104 / 105) | <!-- cf:const-generics -->100.0% (130 / 130) | `generic_const_exprs`; `type_name` of a const generic instance ([const-generic-type_name](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/const-generics/const-generic-type_name.rs)) |
| generic associated types | <!-- ui:generic-associated-types -->100.0% (45 / 45) | <!-- cf:generic-associated-types -->95.2% (60 / 63) | |
| casts | <!-- ui:cast -->100.0% (29 / 29) | <!-- cf:cast -->100.0% (48 / 48) | `as _` / `as *const _` take the source or expected type; a pointer of unknown kind is E0641 |
| `impl Trait` | <!-- ui:impl-trait -->96.7% (117 / 121) | <!-- cf:impl-trait -->98.2% (163 / 166) | type alias `impl Trait` (TAIT). Return position works, also nested (`-> Option<impl Debug>`), in trait methods and generic fns (typed per instance) |
| layout | <!-- ui:packed,layout -->96.9% (31 / 32) | <!-- cf:packed,layout -->95.0% (19 / 20) | no niche optimization (see enums) |

Also supported, with no directory of their own: type aliases and paths (`impl foo::Point`) as impl self types,
discriminants from constants and earlier variants, where clauses on concrete types; GAT bindings, `dyn for<'a> Fn`,
2015 anonymous parameters, raw lifetimes `'r#a`, half-open range patterns, shebangs, Unicode white space;
`macro_rules!` fragments matched by kind (`ident`, `literal`, `lifetime`, `vis`); methods of `impl Tr for Box<S>`,
`..b` / `..=b` / `..` values; qualified paths (`<T as Tr>::C`, `<() as Tr>::f()`, associated functions through a type
alias); let chains, also in match guards; inline `const { .. }`, `&raw const` / `&raw mut`.

## Checks (compile-fail)

| check | compile-fail | does not work yet |
|---|---:|---|
| borrow checking: moves, conflicting loans, escapes, mutability ([report 08](docs/reports/2026-11-18-08-borrow-checking.md)) | borrowck <!-- cf:borrowck -->98.3% (349 / 355) | |
| type errors, missing items, generics declarations (E0403, E0207, E0392, E0072 ..) | typeck <!-- cf:typeck -->98.0% (195 / 199), structs <!-- cf:structs -->100.0% (51 / 51) | |
| region errors against signatures ("lifetime may not live long enough", E0621, E0597, E0716, E0515, E0309, E0310, ..; [issue #1](https://github.com/mizchi/zust/issues/1)) | regions <!-- cf:regions -->99.1% (116 / 117), lifetimes <!-- cf:lifetimes -->96.9% (125 / 129) | what a closure's body requires of its fn; higher-ranked trait selection; the requirements of the impl a coercion selects; the prelude's iterators (their types hold no lifetimes) |
| unsafe operations outside `unsafe` (E0133): calls to `unsafe fn` and extern fns, raw pointer derefs, `static mut`, union field reads | — | inside closures or consts; the `unsafe_op_in_unsafe_fn` lint |
| non-exhaustive `match` (E0004): bool, unit, enums, structs and tuples, nested and with or-patterns | — | integer and slice patterns, and types left generic |
| impl methods against the trait's declaration: parameter count (E0050), kind of receiver (E0053) | — | |
| unreachable match arms under `#![deny(unreachable_patterns)]`; array patterns of the wrong length (E0527, E0528) | — | |
| coherence, bounds of blanket impls, dyn compatibility (E0038), the bindings of `dyn Tr<A = T>` against the associated type's bounds | — | done only when T is a primitive, `str` or a struct name |
| lints and warnings | lint <!-- cf:lint -->99.5% (211 / 212) | most lints are not implemented |
| editions | — | 2015-only errors |

## Runtime and std

| area | pass tests | does not work yet |
|---|---:|---|
| the prelude (zustc's own small std; the list is below the table) | — | `std::panic::Location::caller` ([tracked-trait-obj](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/rfcs/rfc-2091-track-caller/tracked-trait-obj.rs)); `type_name` gives the type's short name, not its path ([type-name-intrinsic-usage-61894](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/typeck/type-name-intrinsic-usage-61894.rs)); `thread::park_timeout` ([park-timeout-wakeup-59020](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/std/park-timeout-wakeup-59020.rs)) |
| async / await | <!-- ui:async-await -->94.4% (119 / 126) | an `async fn` runs at once and returns its value: it is not lowered to a state machine that `poll`s, and there is no executor or real `Waker`. Futures implemented and polled by hand work |
| threads | <!-- ui:threads-sendsync -->98.3% (57 / 58) | `thread::scope`; poisoning (a panic does not unwind). OS threads (pthreads) run in parallel: atomic `Arc` and atomics, `Mutex` / `Condvar` / `RwLock` / `Once` / `OnceLock` / `park` on futexes, `mpsc`, `thread_local!` per thread, `thread::Builder` |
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
<details><summary><code>traits</code>: 17 failing (pass tests 245 / 252 · compile-fail 237 / 247)</summary>

| kind | reason | tests | examples |
|---|---|---:|---|
| fail | accepted: no error reported | 7 | [cycle-cache-err-60010.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/traits/cycle-cache-err-60010.rs), [ice-trait-with-default-method-but-no-impl-broken-mir-109869-1.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/traits/ice-trait-with-default-method-but-no-impl-broken-mir-109869-1.rs), [mutual-recursion-issue-75860.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/traits/mutual-recursion-issue-75860.rs) |
| build | cannot infer the type of this closure parameter; add a type annotation | 1 | [pred-known-to-hold-modulo-regions-unsized-tail.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/traits/pred-known-to-hold-modulo-regions-unsized-tail.rs) |
| check | cannot infer type parameter `…` | 1 | [next-solver/generalize/constrain-inference-during-normalize.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/traits/next-solver/generalize/constrain-inference-during-normalize.rs) |
| fail, wrong line | mismatched types: expected `…`, found `…` | 1 | [trait-upcasting/inference-behavior-change-deref.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/traits/trait-upcasting/inference-behavior-change-deref.rs) |
| fail, wrong line | no method `…` on type `…` | 1 | [associated_type_bound/check-trait-object-bounds-3.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/traits/associated_type_bound/check-trait-object-bounds-3.rs) |
| fail, wrong line | type `…` cannot be dereferenced | 1 | [vtable/issue-97381.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/traits/vtable/issue-97381.rs) |
| | 5 other reasons | 5 | |

</details>

<details><summary><code>async-await</code>: 8 failing (pass tests 119 / 126 · compile-fail 166 / 167)</summary>

| kind | reason | tests | examples |
|---|---|---:|---|
| run | run: panicked: assertion `…` failed | 5 | [async-closures/type-name.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/async-await/async-closures/type-name.rs), [async-fn-size-moved-locals.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/async-await/async-fn-size-moved-locals.rs), [async-fn-size-uninit-locals.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/async-await/async-fn-size-uninit-locals.rs) |
| check | cannot infer the return type of this closure; annotate it (`…`) | 1 | [issue-105501.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/async-await/issue-105501.rs) |
| fail | accepted: no error reported | 1 | [coroutine-auto-trait-span-issue-155880.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/async-await/coroutine-auto-trait-span-issue-155880.rs) |
| run | run: panicked: expected: > | 1 | [future-sizes/future-as-arg.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/async-await/future-sizes/future-as-arg.rs) |

</details>

<details><summary><code>borrowck</code>: 7 failing (pass tests 88 / 89 · compile-fail 349 / 355)</summary>

| kind | reason | tests | examples |
|---|---|---:|---|
| fail | accepted: no error reported | 3 | [alias-liveness/escaping-bounds-2.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/borrowck/alias-liveness/escaping-bounds-2.rs), [cannot-return-ref-to-fn-param-in-filter-map.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/borrowck/cannot-return-ref-to-fn-param-in-filter-map.rs), [implementation-not-general-enough-ice-133252.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/borrowck/implementation-not-general-enough-ice-133252.rs) |
| check | type annotations needed for `…` | 1 | [async-reference-generality.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/borrowck/async-reference-generality.rs) |
| fail, wrong line | `…` doesn't implement `…` | 1 | [assign-op-invariance-lifetime.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/borrowck/assign-op-invariance-lifetime.rs) |
| fail, wrong line | cannot infer the `…` return type of `…` | 1 | [opaque-types-patterns-subtyping-ice-104779.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/borrowck/opaque-types-patterns-subtyping-ice-104779.rs) |
| fail, wrong line | cannot move out of static item `…` (E0507) | 1 | [move-error-snippets.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/borrowck/move-error-snippets.rs) |

</details>

<details><summary><code>impl-trait</code>: 7 failing (pass tests 117 / 121 · compile-fail 163 / 166)</summary>

| kind | reason | tests | examples |
|---|---|---:|---|
| fail | accepted: no error reported | 3 | [in-trait/cannot-capture-intersection.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/impl-trait/in-trait/cannot-capture-intersection.rs), [issues/issue-100075.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/impl-trait/issues/issue-100075.rs), [recursive-ice-101862.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/impl-trait/recursive-ice-101862.rs) |
| check | cannot infer the `…` return type of `…` | 1 | [lifetime-ambiguity-regression.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/impl-trait/lifetime-ambiguity-regression.rs) |
| check | cannot infer the return type of this closure; annotate it (`…`) | 1 | [nested-hkl-lifetime.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/impl-trait/nested-hkl-lifetime.rs) |
| check | unsupported expression in constant | 1 | [in-ctfe/array-len-size-of.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/impl-trait/in-ctfe/array-len-size-of.rs) |
| run | cannot infer the `…` return type of `…` | 1 | [issues/issue-36792.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/impl-trait/issues/issue-36792.rs) |

</details>

<details><summary><code>nll</code>: 7 failing (pass tests 75 / 76 · compile-fail 181 / 187)</summary>

| kind | reason | tests | examples |
|---|---|---:|---|
| fail | accepted: no error reported | 4 | [closure-requirements/propagate-multiple-requirements.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/nll/closure-requirements/propagate-multiple-requirements.rs), [ice-106874.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/nll/ice-106874.rs), [issue-50716.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/nll/issue-50716.rs) |
| check | cannot infer type parameter `…` | 1 | [issue-63154-normalize.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/nll/issue-63154-normalize.rs) |
| fail, wrong line | `…` is only available in impls | 1 | [user-annotations/constant-in-expr-inherent-2.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/nll/user-annotations/constant-in-expr-inherent-2.rs) |
| fail, wrong line | cannot infer type parameter `…`; use turbofish (`…`) or annotate the fn pointer type | 1 | [user-annotations/method-ufcs-2.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/nll/user-annotations/method-ufcs-2.rs) |

</details>

<details><summary><code>c-variadic</code>: 6 failing (pass tests 2 / 8 · compile-fail 10 / 10)</summary>

| kind | reason | tests | examples |
|---|---|---:|---|
| run | no method `…` on type `…` | 3 | [inherent-method.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/c-variadic/inherent-method.rs), [trait-method.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/c-variadic/trait-method.rs), [valid.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/c-variadic/valid.rs) |
| run | macro `…` is not supported | 1 | [naked.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/c-variadic/naked.rs) |
| run | this function takes N argument but N arguments were supplied (E0061) | 1 | [copy.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/c-variadic/copy.rs) |
| run | this function takes N arguments but N arguments were supplied (E0061) | 1 | [same-program-multiple-abis-x86_64.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/c-variadic/same-program-multiple-abis-x86_64.rs) |

</details>

<details><summary><code>consts</code>: 6 failing (pass tests 275 / 279 · compile-fail 244 / 246)</summary>

| kind | reason | tests | examples |
|---|---|---:|---|
| fail | accepted: no error reported | 2 | [issue-79690.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/consts/issue-79690.rs), [miri_unleashed/feature-gate-unleash_the_miri_inside_of_you.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/consts/miri_unleashed/feature-gate-unleash_the_miri_inside_of_you.rs) |
| run | cannot find value `…` | 1 | [mozjs-error.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/consts/mozjs-error.rs) |
| run | cannot infer the return type of this closure; annotate it (`…`) | 1 | [const_constructor/const-construct-call.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/consts/const_constructor/const-construct-call.rs) |
| run | in static `…`: unsupported reference constant | 1 | [issue-27890.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/consts/issue-27890.rs) |
| run | type annotations needed for an empty array | 1 | [zst_no_llvm_alloc.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/consts/zst_no_llvm_alloc.rs) |

</details>

<details><summary><code>cross-crate</code>: 6 failing (pass tests 51 / 56 · compile-fail 5 / 6)</summary>

| kind | reason | tests | examples |
|---|---|---:|---|
| fail | accepted: no error reported | 1 | [type-default-applied-in-cross-crate-method-lookup.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/cross-crate/type-default-applied-in-cross-crate-method-lookup.rs) |
| run | couldn't find file `…`: No such file or directory (os error N) | 1 | [macro-generated-module-path-resolution.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/cross-crate/macro-generated-module-path-resolution.rs) |
| run | crate `…`: /home/runner/work/zust/zust/out/rust-tests/tests/ui/cross-crate/auxiliary/cci_capture_clause.rs:N:N: mismatched types: expected `…`, found `…` | 1 | [cci_capture_clause.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/cross-crate/cci_capture_clause.rs) |
| run | crate `…`: /home/runner/work/zust/zust/out/rust-tests/tests/ui/cross-crate/cross-crate-method-reexport.rs:N:N: no method `…` on type `…` | 1 | [cross-crate-method-reexport.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/cross-crate/cross-crate-method-reexport.rs) |
| run | crate `…`: /home/runner/work/zust/zust/out/rust-tests/tests/ui/cross-crate/dyn-trait-lifetime-infer-metadata.rs:N:N: `dyn_trait_lifetime_infer_metadata__Foo::foo | 1 | [dyn-trait-lifetime-infer-metadata.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/cross-crate/dyn-trait-lifetime-infer-metadata.rs) |
| run | crate `…`: in static `…`: constants of type `…` are not supported | 1 | [static-init.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/cross-crate/static-init.rs) |

</details>

<details><summary><code>drop</code>: 6 failing (pass tests 65 / 71 · compile-fail 13 / 13)</summary>

| kind | reason | tests | examples |
|---|---|---:|---|
| run | run: panicked: assertion `…` failed | 3 | [drop-order-comparisons-let-chains.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/drop/drop-order-comparisons-let-chains.rs), [if-let-guards-2.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/drop/if-let-guards-2.rs), [repeat-drop.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/drop/repeat-drop.rs) |
| run | `…` without initializer is not supported | 1 | [or-pattern-drop-order.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/drop/or-pattern-drop-order.rs) |
| run | cannot find type `…` | 1 | [box-conditional-drop-allocator.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/drop/box-conditional-drop-allocator.rs) |
| run | run: panicked: Box<dyn Any> | 1 | [dynamic-drop-async.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/drop/dynamic-drop-async.rs) |

</details>

<details><summary><code>lifetimes</code>: 5 failing (pass tests 53 / 54 · compile-fail 125 / 129)</summary>

| kind | reason | tests | examples |
|---|---|---:|---|
| fail | accepted: no error reported | 2 | [conflicting-bounds.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/lifetimes/conflicting-bounds.rs), [implicit-lifetime-in-assoc-type-projection.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/lifetimes/implicit-lifetime-in-assoc-type-projection.rs) |
| fail, wrong line | hiding or eliding a lifetime that's named elsewhere is confusing | 1 | [mismatched-lifetime-syntaxes-details/macro.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/lifetimes/mismatched-lifetime-syntaxes-details/macro.rs) |
| fail, wrong line | lifetime may not live long enough (`…` must outlive `…`) | 1 | [lifetime-errors/ex3-both-anon-regions-2.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/lifetimes/lifetime-errors/ex3-both-anon-regions-2.rs) |
| run | closure may outlive the current function, but it borrows `…`, which is owned by the current function (E0373) | 1 | [any-lifetime-escape-higher-rank.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/lifetimes/any-lifetime-escape-higher-rank.rs) |

</details>

<details><summary><code>typeck</code>: 5 failing (pass tests 26 / 27 · compile-fail 195 / 199)</summary>

| kind | reason | tests | examples |
|---|---|---:|---|
| fail | accepted: no error reported | 2 | [issue-107775.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/typeck/issue-107775.rs), [method-chain-gats.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/typeck/method-chain-gats.rs) |
| fail, wrong line | cannot find type `…` in this scope | 1 | [sugg-swap-equality-in-macro-issue-139050.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/typeck/sugg-swap-equality-in-macro-issue-139050.rs) |
| fail, wrong line | cannot infer type parameter `…` | 1 | [issue-65611.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/typeck/issue-65611.rs) |
| run | run: panicked: assertion `…` failed | 1 | [type-name-intrinsic-usage-61894.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/typeck/type-name-intrinsic-usage-61894.rs) |

</details>

<details><summary><code>coercion</code>: 4 failing (pass tests 44 / 46 · compile-fail 24 / 26)</summary>

| kind | reason | tests | examples |
|---|---|---:|---|
| fail | accepted: no error reported | 2 | [coerce-block-tail-83783.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/coercion/coerce-block-tail-83783.rs), [structural_identity_dependent_reborrows.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/coercion/structural_identity_dependent_reborrows.rs) |
| run | cannot infer the type of this closure parameter; add a type annotation | 1 | [coerce-expect-unsized.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/coercion/coerce-expect-unsized.rs) |
| run | crate `…`: /home/runner/work/zust/zust/out/rust-tests/tests/ui/coercion/issue-N.rs:N:N: cannot find value `…` | 1 | [issue-39823.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/coercion/issue-39823.rs) |

</details>

<details><summary><code>higher-ranked</code>: 4 failing (pass tests 51 / 51 · compile-fail 41 / 45)</summary>

| kind | reason | tests | examples |
|---|---|---:|---|
| fail | accepted: no error reported | 1 | [trait-bounds/normalize-under-binder/issue-62529-3.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/higher-ranked/trait-bounds/normalize-under-binder/issue-62529-3.rs) |
| fail, wrong line | cannot infer the type of this closure parameter; add a type annotation | 1 | [trait-bounds/hrtb-doesnt-borrow-self-1.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/higher-ranked/trait-bounds/hrtb-doesnt-borrow-self-1.rs) |
| fail, wrong line | cannot infer type parameter `…` | 1 | [trait-bounds/issue-62203-hrtb-ice.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/higher-ranked/trait-bounds/issue-62203-hrtb-ice.rs) |
| fail, wrong line | mismatched types: expected `…`, found `…` | 1 | [hrtb-associated-type-leak-check-55731.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/higher-ranked/hrtb-associated-type-leak-check-55731.rs) |

</details>

<details><summary><code>mir</code>: 4 failing (pass tests 45 / 48 · compile-fail 16 / 17)</summary>

| kind | reason | tests | examples |
|---|---|---:|---|
| run | a value of type `…` cannot be built from an iterator over elements of type `…` (E0277) | 2 | [mir_drop_order.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/mir/mir_drop_order.rs), [mir_let_chains_drop_order.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/mir/mir_let_chains_drop_order.rs) |
| fail, wrong line | not an integer constant | 1 | [issue-67947.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/mir/issue-67947.rs) |
| run | crate `…`: /home/runner/work/zust/zust/out/rust-tests/tests/ui/mir/mir_refs_correct.rs:N:N: this variant has fields: use `…` or `…` | 1 | [mir_refs_correct.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/mir/mir_refs_correct.rs) |

</details>

<details><summary><code>closures</code>: 3 failing (pass tests 120 / 121 · compile-fail 116 / 118)</summary>

| kind | reason | tests | examples |
|---|---|---:|---|
| check | cannot infer type parameter `…` | 1 | [ref-binding-lifetime-in-closure-pattern.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/closures/ref-binding-lifetime-in-closure-pattern.rs) |
| fail, wrong line | cannot infer the type of this closure parameter; add a type annotation | 1 | [generic-typed-nested-closures-59494.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/closures/generic-typed-nested-closures-59494.rs) |
| fail, wrong line | type annotations needed for `…` | 1 | [closure-referencing-itself-issue-25954.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/closures/closure-referencing-itself-issue-25954.rs) |

</details>

<details><summary><code>generic-associated-types</code>: 3 failing (pass tests 45 / 45 · compile-fail 60 / 63)</summary>

| kind | reason | tests | examples |
|---|---|---:|---|
| fail | accepted: no error reported | 2 | [issue-74684-1.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/generic-associated-types/issue-74684-1.rs), [issue-88360.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/generic-associated-types/issue-88360.rs) |
| fail, wrong line | not all trait items implemented, missing: `…` in `…` (E0046) | 1 | [unknown-lifetime-ice-119827.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/generic-associated-types/unknown-lifetime-ice-119827.rs) |

</details>

<details><summary><code>lint</code>: 3 failing (pass tests 247 / 249 · compile-fail 211 / 212)</summary>

| kind | reason | tests | examples |
|---|---|---:|---|
| check | cannot find struct | 1 | [use-redundant/use-redundant-multiple-namespaces.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/lint/use-redundant/use-redundant-multiple-namespaces.rs) |
| check | no method `…` on type `…` | 1 | [non-local-defs/generics.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/lint/non-local-defs/generics.rs) |
| fail | accepted: no error reported | 1 | [unused_parens_follow_ident.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/lint/unused_parens_follow_ident.rs) |

</details>

<details><summary><code>parallel-rustc</code>: 3 failing (pass tests 3 / 3 · compile-fail 10 / 13)</summary>

| kind | reason | tests | examples |
|---|---|---:|---|
| fail | accepted: no error reported | 1 | [nested-type-alias-cycle-issue-129911.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/parallel-rustc/nested-type-alias-cycle-issue-129911.rs) |
| fail, wrong line | the placeholder `…` is not allowed within types on item signatures for functions (E0121) | 1 | [variances-cycle-ice-154560.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/parallel-rustc/variances-cycle-ice-154560.rs) |
| fail, wrong line | this struct takes N fields | 1 | [default-trait-shadow-cycle-issue-151358.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/parallel-rustc/default-trait-shadow-cycle-issue-151358.rs) |

</details>

<details><summary><code>parser</code>: 3 failing (pass tests 99 / 99 · compile-fail 751 / 754)</summary>

| kind | reason | tests | examples |
|---|---|---:|---|
| fail, wrong line | circular modules: src/main.rs -> src/circular_modules_hello.rs -> src/main.rs | 1 | [circular_modules_main.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/parser/circular_modules_main.rs) |
| fail, wrong line | circular modules: src/recursive.rs -> src/recursive.rs | 1 | [issues/circular-module-with-doc-comment-issue-97589/circular-module-with-doc-comment-issue-97589.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/parser/issues/circular-module-with-doc-comment-issue-97589/circular-module-with-doc-comment-issue-97589.rs) |
| fail, wrong line | expected `…` (found `…`) | 1 | [recover/recover-pat-range-macro-span-overlap.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/parser/recover/recover-pat-range-macro-span-overlap.rs) |

</details>

<details><summary><code>regions</code>: 3 failing (pass tests 95 / 97 · compile-fail 116 / 117)</summary>

| kind | reason | tests | examples |
|---|---|---:|---|
| fail | accepted: no error reported | 1 | [resolve-re-error-ice.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/regions/resolve-re-error-ice.rs) |
| run | `…` has no implementation for `…` | 1 | [regions-early-bound-trait-param.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/regions/regions-early-bound-trait-param.rs) |
| run | cannot find value `…` | 1 | [regions-mock-codegen.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/regions/regions-mock-codegen.rs) |

</details>

<details><summary><code>resolve</code>: 3 failing (pass tests 38 / 39 · compile-fail 205 / 207)</summary>

| kind | reason | tests | examples |
|---|---|---:|---|
| fail, wrong line | the type parameter `…` is not constrained by the impl trait, self type, or predicates (E0207) | 1 | [query-cycle-issue-124901.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/resolve/query-cycle-issue-124901.rs) |
| fail, wrong line | unterminated item starting here (byte N) | 1 | [parse-error-resolve.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/resolve/parse-error-resolve.rs) |
| run | run: panicked: assertion `…` failed | 1 | [shadow-primitives.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/resolve/shadow-primitives.rs) |

</details>
<!-- /auto:failures -->
