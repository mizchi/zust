# What is supported

The percentages are rustc's own UI tests that pass in that area: run-pass + check-pass + build-pass of the tests/ui
directories named in the comment next to the number (`ui:`), or compile-fail (`cf:`). They count only the tests
`bench/rust_ui.py` can ask zustc to handle (no nightly features, auxiliary crates that are proc macros or have nightly
features, special flags or targets other than Linux x86-64), so 100% does not mean every test of a directory
passes. They were measured
<!-- measured -->2026-12-22, 934f043<!-- /measured --> by CI on each push to main (bench.yml runs `bench/rust_ui.py`, then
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
| `for` / `while` / `loop`, labels | <!-- ui:for-loop-while,loops,label -->96.7% (58 / 60) | <!-- cf:for-loop-while,loops,label -->100.0% (44 / 44) | |
| enums, `#[repr(u8)]`, auto-sized tags | <!-- ui:enum,enum-discriminant -->93.8% (45 / 48) | <!-- cf:enum,enum-discriminant -->97.0% (32 / 33) | niche layouts: `Option<&T>` and nested `Option`s take a tag of their own ([issue-32498](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/generics/issue-32498.rs), [enum-layout-optimization](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/structs-enums/enum-layout-optimization.rs)) |
| `cfg` | <!-- ui:cfg -->95.0% (19 / 20) | <!-- cf:cfg -->100.0% (15 / 15) | |
| bindings, patterns, slice patterns, or-patterns (also with guards) | <!-- ui:binding,pattern,or-patterns -->97.9% (184 / 188) | <!-- cf:binding,pattern,or-patterns -->98.0% (198 / 202) | |
| `match` | <!-- ui:match -->97.6% (40 / 41) | <!-- cf:match -->93.5% (43 / 46) | |
| name resolution | <!-- ui:resolve -->92.3% (36 / 39) | <!-- cf:resolve -->97.6% (202 / 207) | a `::name` path in edition 2018 is a crate's even beside a module of that name (`mod std` and `use ::std::io`) ([uniform-paths/basic](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/uniform-paths/basic.rs)) |
| imports, `use` | <!-- ui:imports -->95.4% (103 / 108) | <!-- cf:imports -->85.8% (133 / 155) | |
| statics: ints, floats, raw pointers, fn pointers, `const fn` calls | <!-- ui:statics -->100.0% (26 / 26) | <!-- cf:statics -->83.3% (15 / 18) | |
| structs, `..base` (field by field) | <!-- ui:structs,structs-enums -->93.0% (93 / 100) | <!-- cf:structs,structs-enums -->98.5% (67 / 68) | |
| parser | <!-- ui:parser -->97.0% (96 / 99) | <!-- cf:parser -->99.2% (748 / 754) | |
| closures (capture, `Fn` traits, `move`; with no captures also as fn pointers) | <!-- ui:closures,unboxed-closures,functions-closures -->93.4% (183 / 196) | <!-- cf:closures,unboxed-closures,functions-closures -->95.1% (136 / 143) | moving a captured value out of a closure; a closure's return type that only its uses tell |
| derives: `Debug`, `Clone`, `Copy`, `PartialEq`/`Eq`, `PartialOrd`/`Ord`, `Hash`, `Default` | <!-- ui:derives,deriving -->100.0% (45 / 45) | <!-- cf:derives,deriving -->97.8% (44 / 45) | |
| associated types | <!-- ui:associated-types -->98.6% (142 / 144) | <!-- cf:associated-types -->94.7% (108 / 114) | |
| generics | <!-- ui:generics -->95.5% (42 / 44) | <!-- cf:generics -->96.4% (53 / 55) | a type parameter known only from the expected type is not inferred. An integer literal for `T: Foo` takes the one integer type that implements Foo |
| consts | <!-- ui:consts -->94.3% (263 / 279) | <!-- cf:consts -->94.3% (232 / 246) | heap values, generic `const fn`; a const of a generic impl (`const C: Option<T> = None`) takes its type at each use |
| drop | <!-- ui:drop -->84.5% (60 / 71) | <!-- cf:drop -->76.9% (10 / 13) | drops during unwinding ([drop-trait-enum](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/drop/drop-trait-enum.rs)); a `Vec` drops its elements last to first; a plain block that is another block's tail drops its tail's temporaries at its own end (before edition 2024) |
| traits | <!-- ui:traits -->96.4% (243 / 252) | <!-- cf:traits -->91.9% (227 / 247) | a type argument taken from the one impl a `dyn` coercion selects ([infer-struct-with-trait-object](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/typeck/infer-struct-with-trait-object.rs)); overlap with std's own impls is not checked ([issue #2](https://github.com/mizchi/zust/issues/2)) |
| `macro_rules!` | <!-- ui:macros -->94.3% (150 / 159) | <!-- cf:macros -->93.8% (167 / 178) | doc comments matched as `#[doc = ..]` attributes ([macro-doc-raw-str-hashes](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/macros/macro-doc-raw-str-hashes.rs)); hygiene beyond `let`, labels and arm bindings; not every fragment kind |
| unions | <!-- ui:union -->92.6% (25 / 27) | <!-- cf:union -->93.3% (28 / 30) | `union` as a name ([union-backcomp](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/union/union-backcomp.rs)); derives of unions ([union-derive-rpass](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/union/union-derive-rpass.rs)) |
| const generics | <!-- ui:const-generics -->87.6% (92 / 105) | <!-- cf:const-generics -->96.2% (125 / 130) | `generic_const_exprs`; `type_name` of a const generic instance ([const-generic-type_name](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/const-generics/const-generic-type_name.rs)) |
| generic associated types | <!-- ui:generic-associated-types -->100.0% (45 / 45) | <!-- cf:generic-associated-types -->92.1% (58 / 63) | |
| casts | <!-- ui:cast -->100.0% (29 / 29) | <!-- cf:cast -->97.9% (47 / 48) | `as _` / `as *const _` take the source or expected type; a pointer of unknown kind is E0641 |
| `impl Trait` | <!-- ui:impl-trait -->96.7% (117 / 121) | <!-- cf:impl-trait -->97.6% (162 / 166) | type alias `impl Trait` (TAIT). Return position works, also nested (`-> Option<impl Debug>`), in trait methods and generic fns (typed per instance) |
| layout | <!-- ui:packed,layout -->90.6% (29 / 32) | <!-- cf:packed,layout -->95.0% (19 / 20) | no niche optimization (see enums) |

Also supported, with no directory of their own: type aliases and paths (`impl foo::Point`) as impl self types,
discriminants from constants and earlier variants, where clauses on concrete types; GAT bindings, `dyn for<'a> Fn`,
2015 anonymous parameters, raw lifetimes `'r#a`, half-open range patterns, shebangs, Unicode white space;
`macro_rules!` fragments matched by kind (`ident`, `literal`, `lifetime`, `vis`); methods of `impl Tr for Box<S>`,
`..b` / `..=b` / `..` values; qualified paths (`<T as Tr>::C`, `<() as Tr>::f()`, associated functions through a type
alias); let chains, also in match guards; inline `const { .. }`, `&raw const` / `&raw mut`.

## Checks (compile-fail)

| check | compile-fail | does not work yet |
|---|---:|---|
| borrow checking: moves, conflicting loans, escapes, mutability ([report 08](docs/reports/2026-11-18-08-borrow-checking.md)) | borrowck <!-- cf:borrowck -->95.5% (339 / 355) | |
| type errors, missing items, generics declarations (E0403, E0207, E0392, E0072 ..) | typeck <!-- cf:typeck -->97.5% (194 / 199), structs <!-- cf:structs -->98.0% (50 / 51) | |
| region errors against signatures ("lifetime may not live long enough", E0621, E0597, E0716, E0515, E0309, E0310, ..; [issue #1](https://github.com/mizchi/zust/issues/1)) | regions <!-- cf:regions -->99.1% (116 / 117), lifetimes <!-- cf:lifetimes -->94.6% (122 / 129) | what a closure's body requires of its fn; higher-ranked trait selection; the requirements of the impl a coercion selects; the prelude's iterators (their types hold no lifetimes) |
| unsafe operations outside `unsafe` (E0133): calls to `unsafe fn` and extern fns, raw pointer derefs, `static mut`, union field reads | — | inside closures or consts; the `unsafe_op_in_unsafe_fn` lint |
| non-exhaustive `match` (E0004): bool, unit, enums, structs and tuples, nested and with or-patterns | — | integer and slice patterns, and types left generic |
| impl methods against the trait's declaration: parameter count (E0050), kind of receiver (E0053) | — | |
| unreachable match arms under `#![deny(unreachable_patterns)]`; array patterns of the wrong length (E0527, E0528) | — | |
| coherence, bounds of blanket impls, dyn compatibility (E0038), the bindings of `dyn Tr<A = T>` against the associated type's bounds | — | done only when T is a primitive, `str` or a struct name |
| lints and warnings | lint <!-- cf:lint -->96.7% (205 / 212) | most lints are not implemented |
| editions | — | 2015-only errors |

## Runtime and std

| area | pass tests | does not work yet |
|---|---:|---|
| the prelude (zustc's own small std; the list is below the table) | — | `std::panic::Location::caller` ([tracked-trait-obj](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/rfcs/rfc-2091-track-caller/tracked-trait-obj.rs)); `type_name` gives the type's short name, not its path ([type-name-intrinsic-usage-61894](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/typeck/type-name-intrinsic-usage-61894.rs)); `thread::park_timeout` ([park-timeout-wakeup-59020](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/std/park-timeout-wakeup-59020.rs)) |
| async / await | <!-- ui:async-await -->91.3% (115 / 126) | an `async fn` runs at once and returns its value: it is not lowered to a state machine that `poll`s, and there is no executor or real `Waker`. Futures implemented and polled by hand work |
| threads | <!-- ui:threads-sendsync -->94.8% (55 / 58) | `thread::scope`; poisoning (a panic does not unwind). OS threads (pthreads) run in parallel: atomic `Arc` and atomics, `Mutex` / `Condvar` / `RwLock` / `Once` / `OnceLock` / `park` on futexes, `mpsc`, `thread_local!` per thread, `thread::Builder` |
| iterators | <!-- ui:iterators -->94.4% (17 / 18) | `iter::empty()` cannot infer its item from the target |
| FFI | <!-- ui:abi -->85.1% (40 / 47) | structs by value, other ABIs; scalars only |
| panics | <!-- ui:panics -->55.6% (5 / 9) | a panic aborts: no unwinding, `catch_unwind` ([catch-unwind-bang](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/panics/catch-unwind-bang.rs)), `set_hook` ([panic-handler-chain](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/panics/panic-handler-chain.rs)) |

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
<details><summary><code>consts</code>: 30 failing (pass tests 263 / 279 · compile-fail 232 / 246)</summary>

| kind | reason | tests | examples |
|---|---|---:|---|
| fail | accepted: no error reported | 8 | [const-eval/ptr_fragments_mixed.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/consts/const-eval/ptr_fragments_mixed.rs), [const-eval/ub-enum-overwrite.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/consts/const-eval/ub-enum-overwrite.rs), [const_in_pattern/cross-crate-fail.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/consts/const_in_pattern/cross-crate-fail.rs) |
| check | array length must be a literal or a const | 2 | [issue-66342.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/consts/issue-66342.rs), [issue-66397.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/consts/issue-66397.rs) |
| run | in static `…`: unsupported statement in a const fn | 2 | [locals-in-const-fn.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/consts/locals-in-const-fn.rs), [promotion-mutable-ref.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/consts/promotion-mutable-ref.rs) |
| build | in constant `…`: N:N: internal: unknown closure | 1 | [control-flow/dead_branches_dont_eval.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/consts/control-flow/dead_branches_dont_eval.rs) |
| check | unsupported expression in constant | 1 | [const-eval/duration_conversion.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/consts/const-eval/duration_conversion.rs) |
| fail, wrong line | `…` items in this context need a name | 1 | [const-eval/ptr_fragments_in_final.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/consts/const-eval/ptr_fragments_in_final.rs) |
| | 15 other reasons | 15 | |

</details>

<details><summary><code>traits</code>: 29 failing (pass tests 243 / 252 · compile-fail 227 / 247)</summary>

| kind | reason | tests | examples |
|---|---|---:|---|
| fail | accepted: no error reported | 15 | [cycle-cache-err-60010.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/traits/cycle-cache-err-60010.rs), [do-not-mention-type-params-by-name-in-suggestion-issue-96292.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/traits/do-not-mention-type-params-by-name-in-suggestion-issue-96292.rs), [ice-trait-with-default-method-but-no-impl-broken-mir-109869-1.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/traits/ice-trait-with-default-method-but-no-impl-broken-mir-109869-1.rs) |
| fail, wrong line | mismatched types: expected `…`, found `…` | 2 | [object/incomplete-multiple-super-projection.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/traits/object/incomplete-multiple-super-projection.rs), [trait-upcasting/inference-behavior-change-deref.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/traits/trait-upcasting/inference-behavior-change-deref.rs) |
| build | cannot infer the type of this closure parameter; add a type annotation | 1 | [pred-known-to-hold-modulo-regions-unsized-tail.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/traits/pred-known-to-hold-modulo-regions-unsized-tail.rs) |
| check | cannot infer the type of `…`; annotate it | 1 | [vtable/issue-91807.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/traits/vtable/issue-91807.rs) |
| check | cannot infer type parameter `…` | 1 | [next-solver/generalize/constrain-inference-during-normalize.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/traits/next-solver/generalize/constrain-inference-during-normalize.rs) |
| fail, wrong line | no method `…` on type `…` | 1 | [associated_type_bound/check-trait-object-bounds-3.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/traits/associated_type_bound/check-trait-object-bounds-3.rs) |
| | 8 other reasons | 8 | |

</details>

<details><summary><code>imports</code>: 27 failing (pass tests 103 / 108 · compile-fail 133 / 155)</summary>

| kind | reason | tests | examples |
|---|---|---:|---|
| fail | accepted: no error reported | 22 | [ambiguous-11.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/imports/ambiguous-11.rs), [ambiguous-8.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/imports/ambiguous-8.rs), [ambiguous-trait-in-scope.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/imports/ambiguous-trait-in-scope.rs) |
| build | crate `…`: /home/runner/work/zust/zust/out/rust-tests/tests/ui/imports/ambiguous-reachable.rs:N:N: cannot find value `…` (unsupported path) | 1 | [ambiguous-reachable.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/imports/ambiguous-reachable.rs) |
| check | macro `…` is not supported | 1 | [extern-prelude-extern-crate-shadowing.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/imports/extern-prelude-extern-crate-shadowing.rs) |
| check | no method `…` on type `…` | 1 | [underscore-imports/intercrate.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/imports/underscore-imports/intercrate.rs) |
| run | crate `…`: /home/runner/work/zust/zust/out/rust-tests/tests/ui/imports/auxiliary/extern-crate-indirect-fn-ptr-aux-N.rs:N:N: cannot find type `…` | 1 | [extern-crate-indirect-fn-ptr.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/imports/extern-crate-indirect-fn-ptr.rs) |
| run | run: panicked: assertion `…` failed | 1 | [typeid-cross-crate.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/imports/typeid-cross-crate.rs) |

</details>

<details><summary><code>rfcs</code>: 22 failing (pass tests 77 / 86 · compile-fail 86 / 99)</summary>

| kind | reason | tests | examples |
|---|---|---:|---|
| fail | accepted: no error reported | 10 | [rfc-2005-default-binding-mode/issue-44912-or.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/rfcs/rfc-2005-default-binding-mode/issue-44912-or.rs), [rfc-2008-non-exhaustive/enum-as-cast.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/rfcs/rfc-2008-non-exhaustive/enum-as-cast.rs), [rfc-2008-non-exhaustive/improper_ctypes/extern_crate_improper.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/rfcs/rfc-2008-non-exhaustive/improper_ctypes/extern_crate_improper.rs) |
| run | run: panicked: assertion `…` failed | 3 | [rfc-2091-track-caller/track-caller-ffi.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/rfcs/rfc-2091-track-caller/track-caller-ffi.rs), [rfc-2091-track-caller/tracked-trait-impls.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/rfcs/rfc-2091-track-caller/tracked-trait-impls.rs), [rfc-2091-track-caller/tracked-trait-obj.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/rfcs/rfc-2091-track-caller/tracked-trait-obj.rs) |
| run | `…` must be `…` | 2 | [rfc-1937-termination-trait/termination-trait-for-exitcode.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/rfcs/rfc-1937-termination-trait/termination-trait-for-exitcode.rs), [rfc-1937-termination-trait/termination-trait-for-impl-termination.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/rfcs/rfc-1937-termination-trait/termination-trait-for-impl-termination.rs) |
| check | `…` doesn't implement `…` | 1 | [rfc-2361-dbg-macro/dbg-macro-ref-impl.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/rfcs/rfc-2361-dbg-macro/dbg-macro-ref-impl.rs) |
| check | cannot use `…` because it was mutably borrowed (at N:N) | 1 | [rfc-2008-non-exhaustive/borrowck-exhaustive.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/rfcs/rfc-2008-non-exhaustive/borrowck-exhaustive.rs) |
| check | no rules of `…` matched this call | 1 | [rfc-3348-c-string-literals/pre-2021-lexing.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/rfcs/rfc-3348-c-string-literals/pre-2021-lexing.rs) |
| | 4 other reasons | 4 | |

</details>

<details><summary><code>coherence</code>: 20 failing (pass tests 26 / 31 · compile-fail 37 / 52)</summary>

| kind | reason | tests | examples |
|---|---|---:|---|
| fail | accepted: no error reported | 13 | [coherence-all-remote.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/coherence/coherence-all-remote.rs), [coherence-bigint-param.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/coherence/coherence-bigint-param.rs), [coherence-lone-type-parameter.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/coherence/coherence-lone-type-parameter.rs) |
| check | cannot find type `…` | 1 | [pr-review-132289-1.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/coherence/pr-review-132289-1.rs) |
| check | conflicting implementations of trait `…` for `…` | 1 | [error-type-coherence-no-ice.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/coherence/error-type-coherence-no-ice.rs) |
| check | unsupported impl self type | 1 | [orphan-check-projections-covering.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/coherence/orphan-check-projections-covering.rs) |
| fail, wrong line | cannot find associated type `…` for `…` | 1 | [illegal-copy-bad-projection.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/coherence/illegal-copy-bad-projection.rs) |
| fail, wrong line | conflicting implementations of trait `…` (E0119) | 1 | [coherence-cross-crate-conflict.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/coherence/coherence-cross-crate-conflict.rs) |
| | 2 other reasons | 2 | |

</details>

<details><summary><code>macros</code>: 20 failing (pass tests 150 / 159 · compile-fail 167 / 178)</summary>

| kind | reason | tests | examples |
|---|---|---:|---|
| fail | accepted: no error reported | 8 | [issue-19163.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/macros/issue-19163.rs), [macro-crate-nonterminal-non-root.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/macros/macro-crate-nonterminal-non-root.rs), [macro-or-patterns-back-compat.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/macros/macro-or-patterns-back-compat.rs) |
| run | run: panicked: explicit panic | 2 | [cfg-expr.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/macros/cfg-expr.rs), [cfg_select-expr.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/macros/cfg_select-expr.rs) |
| check | cannot write into `…` | 1 | [format-args-temporaries-async.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/macros/format-args-temporaries-async.rs) |
| check | macro `…` is not supported | 1 | [expand-full-in-format-str.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/macros/expand-full-in-format-str.rs) |
| check | mismatched types: expected `…`, found `…` | 1 | [assert-desugaring-145770.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/macros/assert-desugaring-145770.rs) |
| fail, wrong line | cannot find macro `…` in this scope | 1 | [non-fmt-panic.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/macros/non-fmt-panic.rs) |
| | 6 other reasons | 6 | |

</details>

<details><summary><code>async-await</code>: 19 failing (pass tests 115 / 126 · compile-fail 159 / 167)</summary>

| kind | reason | tests | examples |
|---|---|---:|---|
| fail | accepted: no error reported | 7 | [async-closures/cast-as-infer-self-borrows.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/async-await/async-closures/cast-as-infer-self-borrows.rs), [async-is-unwindsafe.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/async-await/async-is-unwindsafe.rs), [coroutine-auto-trait-span-issue-155880.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/async-await/coroutine-auto-trait-span-issue-155880.rs) |
| run | run: panicked: assertion `…` failed | 5 | [async-closures/type-name.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/async-await/async-closures/type-name.rs), [async-fn-size-moved-locals.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/async-await/async-fn-size-moved-locals.rs), [async-fn-size-uninit-locals.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/async-await/async-fn-size-uninit-locals.rs) |
| build | crate `…`: /home/runner/work/zust/zust/out/rust-tests/tests/ui/async-await/async-closures/refd.rs:N:N: the trait bound `…` is not satisfied (for `__imp | 1 | [async-closures/refd.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/async-await/async-closures/refd.rs) |
| check | cannot infer the return type of this closure; annotate it (`…`) | 1 | [issue-105501.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/async-await/issue-105501.rs) |
| check | use of moved value: `…` (moved at N:N) | 1 | [async-closures/no-borrow-from-env.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/async-await/async-closures/no-borrow-from-env.rs) |
| fail, wrong line | in <zustc prelude>:N:N (`…`): no method named `…` found for `…` | 1 | [issue-72442.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/async-await/issue-72442.rs) |
| | 3 other reasons | 3 | |

</details>

<details><summary><code>borrowck</code>: 18 failing (pass tests 87 / 89 · compile-fail 339 / 355)</summary>

| kind | reason | tests | examples |
|---|---|---:|---|
| fail | accepted: no error reported | 12 | [alias-liveness/escaping-bounds-2.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/borrowck/alias-liveness/escaping-bounds-2.rs), [borrowck-in-static.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/borrowck/borrowck-in-static.rs), [cannot-return-ref-to-fn-param-in-filter-map.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/borrowck/cannot-return-ref-to-fn-param-in-filter-map.rs) |
| check | type annotations needed for `…` | 1 | [async-reference-generality.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/borrowck/async-reference-generality.rs) |
| fail, wrong line | `…` doesn't implement `…` | 1 | [assign-op-invariance-lifetime.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/borrowck/assign-op-invariance-lifetime.rs) |
| fail, wrong line | cannot infer the `…` return type of `…` | 1 | [opaque-types-patterns-subtyping-ice-104779.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/borrowck/opaque-types-patterns-subtyping-ice-104779.rs) |
| fail, wrong line | cannot move out of static item `…` (E0507) | 1 | [move-error-snippets.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/borrowck/move-error-snippets.rs) |
| fail, wrong line | the method `…` exists for struct `…`, but its trait bounds were not satisfied (E0599) | 1 | [accidentally-cloning-ref-borrow-error.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/borrowck/accidentally-cloning-ref-borrow-error.rs) |
| | 1 other reasons | 1 | |

</details>

<details><summary><code>const-generics</code>: 18 failing (pass tests 92 / 105 · compile-fail 125 / 130)</summary>

| kind | reason | tests | examples |
|---|---|---:|---|
| check | mismatched types: expected `…`, found `…` | 2 | [arg-in-pat-3.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/const-generics/arg-in-pat-3.rs), [defaults/type-default-const-param-name.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/const-generics/defaults/type-default-const-param-name.rs) |
| build | cannot infer type parameter `…` | 1 | [issues/issue-70180-1-stalled_on.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/const-generics/issues/issue-70180-1-stalled_on.rs) |
| check | cannot find constant `…` | 1 | [issues/issue-96654.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/const-generics/issues/issue-96654.rs) |
| check | cannot find value `…` (unsupported path) | 1 | [array-impls/alloc-types-impls-length-33.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/const-generics/array-impls/alloc-types-impls-length-33.rs) |
| check | expected `…` (found `…`) | 1 | [early/const_arg_trivial_macro_expansion-3-pass.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/const-generics/early/const_arg_trivial_macro_expansion-3-pass.rs) |
| check | type annotations needed for `…` | 1 | [arg-in-pat-1.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/const-generics/arg-in-pat-1.rs) |
| | 11 other reasons | 11 | |

</details>

<details><summary><code>closures</code>: 16 failing (pass tests 112 / 121 · compile-fail 111 / 118)</summary>

| kind | reason | tests | examples |
|---|---|---:|---|
| fail | accepted: no error reported | 4 | [2229_closure_analysis/match/partial-move.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/closures/2229_closure_analysis/match/partial-move.rs), [closure-return-block-note-issue-155670.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/closures/closure-return-block-note-issue-155670.rs), [print/closure-print-generic-1.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/closures/print/closure-print-generic-1.rs) |
| run | moving a captured value out of a closure is not supported | 2 | [2229_closure_analysis/migrations/precise_no_migrations.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/closures/2229_closure_analysis/migrations/precise_no_migrations.rs), [2229_closure_analysis/run_pass/fru_syntax.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/closures/2229_closure_analysis/run_pass/fru_syntax.rs) |
| check | cannot assign to `…` because it is borrowed (at N:N) | 1 | [2229_closure_analysis/deref-mut-in-pattern.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/closures/2229_closure_analysis/deref-mut-in-pattern.rs) |
| check | cannot infer type parameter `…` | 1 | [ref-binding-lifetime-in-closure-pattern.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/closures/ref-binding-lifetime-in-closure-pattern.rs) |
| check | moving a captured value out of a closure is not supported | 1 | [2229_closure_analysis/migrations/closure-body-macro-fragment.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/closures/2229_closure_analysis/migrations/closure-body-macro-fragment.rs) |
| check | type annotations needed for `…` | 1 | [issue-87814-1.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/closures/issue-87814-1.rs) |
| | 6 other reasons | 6 | |

</details>

<details><summary><code>lint</code>: 16 failing (pass tests 240 / 249 · compile-fail 205 / 212)</summary>

| kind | reason | tests | examples |
|---|---|---:|---|
| fail | accepted: no error reported | 5 | [semicolon-in-expressions-from-macros/foreign-crate.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/lint/semicolon-in-expressions-from-macros/foreign-crate.rs), [unaligned_references_external_macro.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/lint/unaligned_references_external_macro.rs), [unused/lint-unused-extern-crate.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/lint/unused/lint-unused-extern-crate.rs) |
| check | no method `…` on type `…` | 2 | [non-local-defs/generics.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/lint/non-local-defs/generics.rs), [unused_import_warning_issue_45268.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/lint/unused_import_warning_issue_45268.rs) |
| check | cannot find struct | 1 | [use-redundant/use-redundant-multiple-namespaces.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/lint/use-redundant/use-redundant-multiple-namespaces.rs) |
| check | include macro expected single expression in `…` | 1 | [expansion-time.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/lint/expansion-time.rs) |
| check | no method named `…` found for `…` | 1 | [issue-112489.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/lint/issue-112489.rs) |
| check | not a literal | 1 | [unreachable_pub.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/lint/unreachable_pub.rs) |
| | 5 other reasons | 5 | |

</details>

<details><summary><code>drop</code>: 14 failing (pass tests 60 / 71 · compile-fail 10 / 13)</summary>

| kind | reason | tests | examples |
|---|---|---:|---|
| fail | accepted: no error reported | 3 | [lint-tail-expr-drop-order-borrowck.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/drop/lint-tail-expr-drop-order-borrowck.rs), [lint-tail-expr-drop-order.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/drop/lint-tail-expr-drop-order.rs), [tail_expr_drop_order-on-coroutine-unwind.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/drop/tail_expr_drop_order-on-coroutine-unwind.rs) |
| run | run: panicked: assertion `…` failed | 3 | [drop-order-comparisons-let-chains.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/drop/drop-order-comparisons-let-chains.rs), [if-let-guards-2.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/drop/if-let-guards-2.rs), [repeat-drop.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/drop/repeat-drop.rs) |
| run | `…` without initializer is not supported | 1 | [or-pattern-drop-order.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/drop/or-pattern-drop-order.rs) |
| run | cannot find type `…` | 1 | [box-conditional-drop-allocator.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/drop/box-conditional-drop-allocator.rs) |
| run | cannot index into a value of type `…` | 1 | [issue-30018-nopanic.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/drop/issue-30018-nopanic.rs) |
| run | run: panicked: Box<dyn Any> | 1 | [dynamic-drop-async.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/drop/dynamic-drop-async.rs) |
| | 4 other reasons | 4 | |

</details>

<details><summary><code>suggestions</code>: 12 failing (pass tests 4 / 4 · compile-fail 388 / 400)</summary>

| kind | reason | tests | examples |
|---|---|---:|---|
| fail | accepted: no error reported | 9 | [issue-97760.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/suggestions/issue-97760.rs), [issue-98500.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/suggestions/issue-98500.rs), [missing-bound-in-manual-copy-impl-2.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/suggestions/missing-bound-in-manual-copy-impl-2.rs) |
| fail, wrong line | `…` is not an iterator (E0277) | 1 | [suggest-remove-refs-3.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/suggestions/suggest-remove-refs-3.rs) |
| fail, wrong line | cannot find trait `…` | 1 | [issue-68049-1.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/suggestions/issue-68049-1.rs) |
| fail, wrong line | cannot infer the return type of this closure; annotate it (`…`) | 1 | [cow-into-owned-suggestion.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/suggestions/cow-into-owned-suggestion.rs) |

</details>

<details><summary><code>lifetimes</code>: 11 failing (pass tests 50 / 54 · compile-fail 122 / 129)</summary>

| kind | reason | tests | examples |
|---|---|---:|---|
| fail | accepted: no error reported | 4 | [conflicting-bounds.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/lifetimes/conflicting-bounds.rs), [implicit-lifetime-in-assoc-type-projection.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/lifetimes/implicit-lifetime-in-assoc-type-projection.rs), [iterator-trait-lifetime-error-13058.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/lifetimes/iterator-trait-lifetime-error-13058.rs) |
| check | cannot infer the type of this closure parameter; add a type annotation | 1 | [bare-trait-object-borrowck.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/lifetimes/bare-trait-object-borrowck.rs) |
| check | compile_error! takes N argument | 1 | [raw/three-tokens.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/lifetimes/raw/three-tokens.rs) |
| check | unsupported type path | 1 | [bare-trait-object.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/lifetimes/bare-trait-object.rs) |
| fail, wrong line | hiding or eliding a lifetime that's named elsewhere is confusing | 1 | [mismatched-lifetime-syntaxes-details/macro.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/lifetimes/mismatched-lifetime-syntaxes-details/macro.rs) |
| fail, wrong line | lifetime may not live long enough (`…` must outlive `…`) | 1 | [lifetime-errors/ex3-both-anon-regions-2.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/lifetimes/lifetime-errors/ex3-both-anon-regions-2.rs) |
| | 2 other reasons | 2 | |

</details>

<details><summary><code>nll</code>: 10 failing (pass tests 73 / 76 · compile-fail 180 / 187)</summary>

| kind | reason | tests | examples |
|---|---|---:|---|
| fail | accepted: no error reported | 5 | [closure-requirements/propagate-multiple-requirements.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/nll/closure-requirements/propagate-multiple-requirements.rs), [ice-106874.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/nll/ice-106874.rs), [issue-50716.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/nll/issue-50716.rs) |
| check | mismatched types: expected `…`, found `…` | 2 | [issue-57280-1.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/nll/issue-57280-1.rs), [issue-57280.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/nll/issue-57280.rs) |
| check | cannot infer type parameter `…` | 1 | [issue-63154-normalize.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/nll/issue-63154-normalize.rs) |
| fail, wrong line | `…` is only available in impls | 1 | [user-annotations/constant-in-expr-inherent-2.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/nll/user-annotations/constant-in-expr-inherent-2.rs) |
| fail, wrong line | cannot infer type parameter `…`; use turbofish (`…`) or annotate the fn pointer type | 1 | [user-annotations/method-ufcs-2.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/nll/user-annotations/method-ufcs-2.rs) |

</details>

<details><summary><code>array-slice-vec</code>: 9 failing (pass tests 49 / 58 · compile-fail 20 / 20)</summary>

| kind | reason | tests | examples |
|---|---|---:|---|
| run | run: panicked: Oh no | 3 | [box-of-array-of-drop-1.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/array-slice-vec/box-of-array-of-drop-1.rs), [box-of-array-of-drop-2.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/array-slice-vec/box-of-array-of-drop-2.rs), [nested-vec-3.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/array-slice-vec/nested-vec-3.rs) |
| build | no method `…` on type `…` | 1 | [large-zst-array-compilation-time-68010.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/array-slice-vec/large-zst-array-compilation-time-68010.rs) |
| check | no method named `…` found for `…` | 1 | [infer_array_len.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/array-slice-vec/infer_array_len.rs) |
| run | in constant `…`: N:N: mismatched types: expected `…`, found `…` | 1 | [subslice-patterns-const-eval-match.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/array-slice-vec/subslice-patterns-const-eval-match.rs) |
| run | mismatched types: expected `…`, found `…` | 1 | [subslice-patterns-const-eval.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/array-slice-vec/subslice-patterns-const-eval.rs) |
| run | run: panicked: assertion `…` failed | 1 | [slice-panic-1.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/array-slice-vec/slice-panic-1.rs) |
| | 1 other reasons | 1 | |

</details>

<details><summary><code>parser</code>: 9 failing (pass tests 96 / 99 · compile-fail 748 / 754)</summary>

| kind | reason | tests | examples |
|---|---|---:|---|
| fail, wrong line | expected `…` (found `…`) | 2 | [issues/diagnostics-parenthesized-type-arguments-issue-120892-1.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/parser/issues/diagnostics-parenthesized-type-arguments-issue-120892-1.rs), [recover/recover-pat-range-macro-span-overlap.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/parser/recover/recover-pat-range-macro-span-overlap.rs) |
| check | cannot index into a value of type `…` | 1 | [macro/macro-braces-dot-question.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/parser/macro/macro-braces-dot-question.rs) |
| check | expected `…` or `…` (found `…`) | 1 | [ty-path-followed-by-single-colon.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/parser/ty-path-followed-by-single-colon.rs) |
| fail, wrong line | circular modules: src/main.rs -> src/circular_modules_hello.rs -> src/main.rs | 1 | [circular_modules_main.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/parser/circular_modules_main.rs) |
| fail, wrong line | circular modules: src/recursive.rs -> src/recursive.rs | 1 | [issues/circular-module-with-doc-comment-issue-97589/circular-module-with-doc-comment-issue-97589.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/parser/issues/circular-module-with-doc-comment-issue-97589/circular-module-with-doc-comment-issue-97589.rs) |
| fail, wrong line | missing condition for `…` expression | 1 | [issues/issue-68091-unicode-ident-after-if.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/parser/issues/issue-68091-unicode-ident-after-if.rs) |
| | 2 other reasons | 2 | |

</details>

<details><summary><code>privacy</code>: 9 failing (pass tests 25 / 28 · compile-fail 71 / 77)</summary>

| kind | reason | tests | examples |
|---|---|---:|---|
| fail | accepted: no error reported | 6 | [issue-17718-const-privacy.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/privacy/issue-17718-const-privacy.rs), [issue-75907_b.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/privacy/issue-75907_b.rs), [privacy5.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/privacy/privacy5.rs) |
| build | crate `…`: /home/runner/work/zust/zust/out/rust-tests/tests/ui/privacy/ctor.rs:N:N: cannot find value `…` (unsupported path) | 1 | [ctor.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/privacy/ctor.rs) |
| check | type annotations needed for `…` | 1 | [issue-57264-2.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/privacy/issue-57264-2.rs) |
| run | run: panicked: called `…` on a `…` value | 1 | [reachable-unnameable-items.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/privacy/reachable-unnameable-items.rs) |

</details>

<details><summary><code>rust-2018</code>: 9 failing (pass tests 14 / 15 · compile-fail 17 / 25)</summary>

| kind | reason | tests | examples |
|---|---|---:|---|
| fail | accepted: no error reported | 4 | [edition-lint-paths.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/rust-2018/edition-lint-paths.rs), [extern-crate-rename.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/rust-2018/extern-crate-rename.rs), [removing-extern-crate-malformed-cfg.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/rust-2018/removing-extern-crate-malformed-cfg.rs) |
| check | cannot find value `…` | 1 | [extern-crate-alias-shadowed-by-module-55759.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/rust-2018/extern-crate-alias-shadowed-by-module-55759.rs) |
| fail, wrong line | at least one trait is required for an object type (found `…`) | 1 | [dyn-trait-compatibility.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/rust-2018/dyn-trait-compatibility.rs) |
| fail, wrong line | cannot find value `…` | 1 | [extern-crate-submod.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/rust-2018/extern-crate-submod.rs) |
| fail, wrong line | outlives requirements can be inferred | 1 | [edition-lint-inter-outlives/edition-lint-infer-outlives-macro.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/rust-2018/edition-lint-inter-outlives/edition-lint-infer-outlives-macro.rs) |
| fail, wrong line | unresolved import `…` (E0432) | 1 | [uniform-paths/prelude-fail-2.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/rust-2018/uniform-paths/prelude-fail-2.rs) |

</details>

<details><summary><code>associated-consts</code>: 8 failing (pass tests 30 / 35 · compile-fail 23 / 26)</summary>

| kind | reason | tests | examples |
|---|---|---:|---|
| fail | accepted: no error reported | 2 | [associated-const-generic-obligations.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/associated-consts/associated-const-generic-obligations.rs), [wrong-projection-self-ty-invalid-bivariant-arg2.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/associated-consts/wrong-projection-self-ty-invalid-bivariant-arg2.rs) |
| run | in constant `…`: N:N: internal: unknown closure | 2 | [mismatched_impl_ty_2.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/associated-consts/mismatched_impl_ty_2.rs), [mismatched_impl_ty_3.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/associated-consts/mismatched_impl_ty_3.rs) |
| build | in constant `…`: N:N: in constant `…`: N:N: cannot find value `…` (unsupported path) | 1 | [traits-associated-consts-ice-56870.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/associated-consts/traits-associated-consts-ice-56870.rs) |
| check | cannot find type `…` | 1 | [associated-const-trait-bound.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/associated-consts/associated-const-trait-bound.rs) |
| fail, wrong line | cycle detected when const-evaluating `…` (E0391) | 1 | [issue-24949-assoc-const-static-recursion-trait-default.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/associated-consts/issue-24949-assoc-const-static-recursion-trait-default.rs) |
| run | crate `…`: /home/runner/work/zust/zust/out/rust-tests/tests/ui/associated-consts/associated-const-match-patterns.rs:N:N: literal patterns need an integer, float, char, b | 1 | [associated-const-match-patterns.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/associated-consts/associated-const-match-patterns.rs) |

</details>

<details><summary><code>associated-types</code>: 8 failing (pass tests 142 / 144 · compile-fail 108 / 114)</summary>

| kind | reason | tests | examples |
|---|---|---:|---|
| fail | accepted: no error reported | 4 | [issue-38821.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/associated-types/issue-38821.rs), [mismatched-types-in-trait-impl-65230.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/associated-types/mismatched-types-in-trait-impl-65230.rs), [normalization-ice-issue-149746.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/associated-types/normalization-ice-issue-149746.rs) |
| check | the trait bound `…` is not satisfied (E0277) | 1 | [issue-91234.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/associated-types/issue-91234.rs) |
| fail, wrong line | expected a type (found `…`) | 1 | [associated-types-eq-2.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/associated-types/associated-types-eq-2.rs) |
| fail, wrong line | the trait bound `…` is not satisfied (E0277) | 1 | [hr-associated-type-bound-2.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/associated-types/hr-associated-type-bound-2.rs) |
| run | unsupported impl self type | 1 | [associated-types-projection-from-known-type-in-impl.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/associated-types/associated-types-projection-from-known-type-in-impl.rs) |

</details>

<details><summary><code>impl-trait</code>: 8 failing (pass tests 117 / 121 · compile-fail 162 / 166)</summary>

| kind | reason | tests | examples |
|---|---|---:|---|
| fail | accepted: no error reported | 4 | [in-trait/cannot-capture-intersection.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/impl-trait/in-trait/cannot-capture-intersection.rs), [in-trait/foreign-dyn-error.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/impl-trait/in-trait/foreign-dyn-error.rs), [issues/issue-100075.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/impl-trait/issues/issue-100075.rs) |
| check | cannot infer the `…` return type of `…` | 1 | [lifetime-ambiguity-regression.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/impl-trait/lifetime-ambiguity-regression.rs) |
| check | cannot infer the return type of this closure; annotate it (`…`) | 1 | [nested-hkl-lifetime.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/impl-trait/nested-hkl-lifetime.rs) |
| check | unsupported expression in constant | 1 | [in-ctfe/array-len-size-of.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/impl-trait/in-ctfe/array-len-size-of.rs) |
| run | cannot infer the `…` return type of `…` | 1 | [issues/issue-36792.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/impl-trait/issues/issue-36792.rs) |

</details>

<details><summary><code>resolve</code>: 8 failing (pass tests 36 / 39 · compile-fail 202 / 207)</summary>

| kind | reason | tests | examples |
|---|---|---:|---|
| fail | accepted: no error reported | 3 | [empty-struct-braces-pat-2.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/resolve/empty-struct-braces-pat-2.rs), [issue-109153.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/resolve/issue-109153.rs), [suggestions/suggest-constructor-cycle-error.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/resolve/suggestions/suggest-constructor-cycle-error.rs) |
| check | type `…` has no fields | 1 | [conflicting-primitive-names.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/resolve/conflicting-primitive-names.rs) |
| fail, wrong line | the type parameter `…` is not constrained by the impl trait, self type, or predicates (E0207) | 1 | [query-cycle-issue-124901.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/resolve/query-cycle-issue-124901.rs) |
| fail, wrong line | unterminated item starting here (byte N) | 1 | [parse-error-resolve.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/resolve/parse-error-resolve.rs) |
| run | expected a function, found `…` | 1 | [type-param-local-var-shadowing.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/resolve/type-param-local-var-shadowing.rs) |
| run | run: panicked: assertion `…` failed | 1 | [shadow-primitives.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/resolve/shadow-primitives.rs) |

</details>

<details><summary><code>abi</code>: 7 failing (pass tests 40 / 47 · compile-fail 1 / 1)</summary>

| kind | reason | tests | examples |
|---|---|---:|---|
| run | passing this struct by value to an extern fn is not supported (only C structs of up to N bytes are) | 4 | [abi-sysv64-arg-passing.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/abi/abi-sysv64-arg-passing.rs), [foreign/foreign-fn-with-byval.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/abi/foreign/foreign-fn-with-byval.rs), [issue-28676.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/abi/issue-28676.rs) |
| run | a pointer to an extern fn that takes or returns a struct by value is not supported | 1 | [nullable-pointer-ffi-compat.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/abi/nullable-pointer-ffi-compat.rs) |
| run | cannot find type `…` | 1 | [variadic-ffi.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/abi/variadic-ffi.rs) |
| run | unsupported item | 1 | [custom.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/abi/custom.rs) |

</details>

<details><summary><code>pattern</code>: 7 failing (pass tests 66 / 69 · compile-fail 170 / 174)</summary>

| kind | reason | tests | examples |
|---|---|---:|---|
| check | mismatched types: expected `…`, found `…` | 1 | [slice-array-infer.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/pattern/slice-array-infer.rs) |
| fail | accepted: no error reported | 1 | [usefulness/nested-non-exhaustive-enums.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/pattern/usefulness/nested-non-exhaustive-enums.rs) |
| fail, wrong line | mismatched types: expected a tuple of N elements, found `…` | 1 | [pat-tuple-bad-type.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/pattern/pat-tuple-bad-type.rs) |
| fail, wrong line | no variant named `…` in `…` | 1 | [issue-92074-macro-ice.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/pattern/issue-92074-macro-ice.rs) |
| fail, wrong line | pattern requires N elements but array has N (E0527) | 1 | [slice-patterns-irrefutable.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/pattern/slice-patterns-irrefutable.rs) |
| run | can't compare `…` with `…` (E0277) | 1 | [move-ref-patterns/move-ref-patterns-dynamic-semantics.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/pattern/move-ref-patterns/move-ref-patterns-dynamic-semantics.rs) |
| | 1 other reasons | 1 | |

</details>

<details><summary><code>type</code>: 7 failing (pass tests 5 / 7 · compile-fail 61 / 66)</summary>

| kind | reason | tests | examples |
|---|---|---:|---|
| fail | accepted: no error reported | 2 | [closure-with-wrong-borrows.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/type/closure-with-wrong-borrows.rs), [type-params-in-different-spaces-2.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/type/type-params-in-different-spaces-2.rs) |
| fail, wrong line | mismatched types: expected `…`, found `…` | 2 | [type-check/point-at-inference-2.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/type/type-check/point-at-inference-2.rs), [type-check/point-at-inference.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/type/type-check/point-at-inference.rs) |
| run | run: panicked: assertion `…` failed | 2 | [type-name-basic.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/type/type-name-basic.rs), [typeid-consistency.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/type/typeid-consistency.rs) |
| fail, wrong line | type annotations needed for `…` | 1 | [type-check/point-at-inference-4.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/type/type-check/point-at-inference-4.rs) |

</details>

<details><summary><code>typeck</code>: 7 failing (pass tests 25 / 27 · compile-fail 194 / 199)</summary>

| kind | reason | tests | examples |
|---|---|---:|---|
| fail | accepted: no error reported | 2 | [issue-107775.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/typeck/issue-107775.rs), [method-chain-gats.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/typeck/method-chain-gats.rs) |
| fail, wrong line | cannot find type `…` in this scope | 1 | [sugg-swap-equality-in-macro-issue-139050.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/typeck/sugg-swap-equality-in-macro-issue-139050.rs) |
| fail, wrong line | cannot infer the type of this `…`; annotate it | 1 | [tag-that-dare-not-speak-its-name.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/typeck/tag-that-dare-not-speak-its-name.rs) |
| fail, wrong line | cannot infer type parameter `…` | 1 | [issue-65611.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/typeck/issue-65611.rs) |
| run | run: panicked: assertion `…` failed | 1 | [type-name-intrinsic-usage-61894.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/typeck/type-name-intrinsic-usage-61894.rs) |
| run | type annotations needed for `…` | 1 | [infer-struct-with-trait-object.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/typeck/infer-struct-with-trait-object.rs) |

</details>

<details><summary><code>c-variadic</code>: 6 failing (pass tests 2 / 8 · compile-fail 10 / 10)</summary>

| kind | reason | tests | examples |
|---|---|---:|---|
| run | no method `…` on type `…` | 3 | [inherent-method.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/c-variadic/inherent-method.rs), [trait-method.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/c-variadic/trait-method.rs), [valid.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/c-variadic/valid.rs) |
| run | macro `…` is not supported | 1 | [naked.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/c-variadic/naked.rs) |
| run | this function takes N argument but N arguments were supplied (E0061) | 1 | [copy.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/c-variadic/copy.rs) |
| run | this function takes N arguments but N arguments were supplied (E0061) | 1 | [same-program-multiple-abis-x86_64.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/c-variadic/same-program-multiple-abis-x86_64.rs) |

</details>

<details><summary><code>coercion</code>: 6 failing (pass tests 42 / 46 · compile-fail 24 / 26)</summary>

| kind | reason | tests | examples |
|---|---|---:|---|
| fail | accepted: no error reported | 2 | [coerce-block-tail-83783.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/coercion/coerce-block-tail-83783.rs), [structural_identity_dependent_reborrows.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/coercion/structural_identity_dependent_reborrows.rs) |
| check | mismatched types: expected `…`, found `…` | 1 | [struct-coerce-vec-to-slice.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/coercion/struct-coerce-vec-to-slice.rs) |
| run | cannot infer the type of this closure parameter; add a type annotation | 1 | [coerce-expect-unsized.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/coercion/coerce-expect-unsized.rs) |
| run | crate `…`: /home/runner/work/zust/zust/out/rust-tests/tests/ui/coercion/issue-N.rs:N:N: cannot find value `…` | 1 | [issue-39823.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/coercion/issue-39823.rs) |
| run | unsupported path | 1 | [coerce-unify.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/coercion/coerce-unify.rs) |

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

<details><summary><code>mir</code>: 6 failing (pass tests 44 / 48 · compile-fail 15 / 17)</summary>

| kind | reason | tests | examples |
|---|---|---:|---|
| run | a value of type `…` cannot be built from an iterator over elements of type `…` (E0277) | 2 | [mir_drop_order.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/mir/mir_drop_order.rs), [mir_let_chains_drop_order.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/mir/mir_let_chains_drop_order.rs) |
| build | the trait bound `…` is not satisfied (E0277) | 1 | [issue-107678-projection-with-lifetime.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/mir/issue-107678-projection-with-lifetime.rs) |
| fail, wrong line | closure may outlive the current function, but it borrows `…`, which is owned by the current function (E0373) | 1 | [mir-build-2021-closure-capture-ice-110453-1.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/mir/mir-build-2021-closure-capture-ice-110453-1.rs) |
| fail, wrong line | not an integer constant | 1 | [issue-67947.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/mir/issue-67947.rs) |
| run | crate `…`: /home/runner/work/zust/zust/out/rust-tests/tests/ui/mir/mir_refs_correct.rs:N:N: this variant has fields: use `…` or `…` | 1 | [mir_refs_correct.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/mir/mir_refs_correct.rs) |

</details>

<details><summary><code>editions</code>: 5 failing (pass tests 8 / 8 · compile-fail 9 / 14)</summary>

| kind | reason | tests | examples |
|---|---|---:|---|
| fail | accepted: no error reported | 5 | [edition-imports-2018.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/editions/edition-imports-2018.rs), [edition-imports-virtual-2015-gated.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/editions/edition-imports-virtual-2015-gated.rs), [edition-keywords-2015-2018-expansion.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/editions/edition-keywords-2015-2018-expansion.rs) |

</details>

<details><summary><code>generic-associated-types</code>: 5 failing (pass tests 45 / 45 · compile-fail 58 / 63)</summary>

| kind | reason | tests | examples |
|---|---|---:|---|
| fail | accepted: no error reported | 2 | [issue-74684-1.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/generic-associated-types/issue-74684-1.rs), [issue-88360.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/generic-associated-types/issue-88360.rs) |
| fail, wrong line | cannot find value `…` | 1 | [issue-68656-unsized-values.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/generic-associated-types/issue-68656-unsized-values.rs) |
| fail, wrong line | no method `…` on type `…` | 1 | [cross-crate-bounds.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/generic-associated-types/cross-crate-bounds.rs) |
| fail, wrong line | not all trait items implemented, missing: `…` in `…` (E0046) | 1 | [unknown-lifetime-ice-119827.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/generic-associated-types/unknown-lifetime-ice-119827.rs) |

</details>

<details><summary><code>structs-enums</code>: 5 failing (pass tests 60 / 65 · compile-fail 17 / 17)</summary>

| kind | reason | tests | examples |
|---|---|---:|---|
| run | run: panicked: assertion `…` failed | 2 | [align-enum.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/structs-enums/align-enum.rs), [nonzero-enum.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/structs-enums/nonzero-enum.rs) |
| run | cannot find struct or variant | 1 | [struct-aliases.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/structs-enums/struct-aliases.rs) |
| run | crate `…`: /home/runner/work/zust/zust/out/rust-tests/tests/ui/structs-enums/struct-aliases-xcrate.rs:N:N: cannot find struct or variant | 1 | [struct-aliases-xcrate.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/structs-enums/struct-aliases-xcrate.rs) |
| run | run: panicked: assertion failed: mem::size_of::<Box<i32>>() == mem::size_of::<Nullable<Box<i32>>>() | 1 | [enum-layout-optimization.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/structs-enums/enum-layout-optimization.rs) |

</details>

<details><summary><code>associated-type-bounds</code>: 4 failing (pass tests 36 / 37 · compile-fail 19 / 22)</summary>

| kind | reason | tests | examples |
|---|---|---:|---|
| fail | accepted: no error reported | 2 | [do-not-look-at-parent-item-in-suggestion-for-type-param-of-current-assoc-item.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/associated-type-bounds/do-not-look-at-parent-item-in-suggestion-for-type-param-of-current-assoc-item.rs), [nested-associated-type-bound-incompleteness.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/associated-type-bounds/nested-associated-type-bound-incompleteness.rs) |
| check | `…` takes N type arguments, but N were given | 1 | [bad-bounds-on-assoc-in-trait.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/associated-type-bounds/bad-bounds-on-assoc-in-trait.rs) |
| fail, wrong line | parameter `…` is never used | 1 | [overlaping-bound-suggestion.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/associated-type-bounds/overlaping-bound-suggestion.rs) |

</details>

<details><summary><code>error-codes</code>: 4 failing (pass tests 1 / 1 · compile-fail 202 / 206)</summary>

| kind | reason | tests | examples |
|---|---|---:|---|
| fail | accepted: no error reported | 3 | [E0227.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/error-codes/E0227.rs), [E0308-2.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/error-codes/E0308-2.rs), [e0119/issue-23563.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/error-codes/e0119/issue-23563.rs) |
| fail, wrong line | conflicting implementations of trait `…` for `…` | 1 | [e0119/complex-impl.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/error-codes/e0119/complex-impl.rs) |

</details>

<details><summary><code>generics</code>: 4 failing (pass tests 42 / 44 · compile-fail 53 / 55)</summary>

| kind | reason | tests | examples |
|---|---|---:|---|
| fail | accepted: no error reported | 1 | [issue-98432.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/generics/issue-98432.rs) |
| fail, wrong line | unsupported impl self type | 1 | [generic-struct-self-unconstrained-inference-vars-69306.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/generics/generic-struct-self-unconstrained-inference-vars-69306.rs) |
| run | cannot find type `…` | 1 | [mid-path-type-params.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/generics/mid-path-type-params.rs) |
| run | crate `…`: /home/runner/work/zust/zust/out/rust-tests/tests/ui/generics/auxiliary/generic-impl-method-match-autoderef-N.rs:N:N: no method named `iter | 1 | [generic-impl-method-match-autoderef-18514.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/generics/generic-impl-method-match-autoderef-18514.rs) |

</details>

<details><summary><code>higher-ranked</code>: 4 failing (pass tests 51 / 51 · compile-fail 41 / 45)</summary>

| kind | reason | tests | examples |
|---|---|---:|---|
| fail | accepted: no error reported | 1 | [trait-bounds/normalize-under-binder/issue-62529-3.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/higher-ranked/trait-bounds/normalize-under-binder/issue-62529-3.rs) |
| fail, wrong line | cannot infer the type of this closure parameter; add a type annotation | 1 | [trait-bounds/hrtb-doesnt-borrow-self-1.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/higher-ranked/trait-bounds/hrtb-doesnt-borrow-self-1.rs) |
| fail, wrong line | cannot infer type parameter `…` | 1 | [trait-bounds/issue-62203-hrtb-ice.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/higher-ranked/trait-bounds/issue-62203-hrtb-ice.rs) |
| fail, wrong line | mismatched types: expected `…`, found `…` | 1 | [hrtb-associated-type-leak-check-55731.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/higher-ranked/hrtb-associated-type-leak-check-55731.rs) |

</details>

<details><summary><code>inference</code>: 4 failing (pass tests 27 / 27 · compile-fail 62 / 66)</summary>

| kind | reason | tests | examples |
|---|---|---:|---|
| fail | accepted: no error reported | 1 | [issue-12028.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/inference/issue-12028.rs) |
| fail, wrong line | cannot infer the return type of this closure; annotate it (`…`) | 1 | [cannot-infer-partial-try-return.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/inference/cannot-infer-partial-try-return.rs) |
| fail, wrong line | in `…`: expected a function | 1 | [return-block-type-inference-15965.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/inference/return-block-type-inference-15965.rs) |
| fail, wrong line | type annotations needed for an empty array | 1 | [need_type_info/for-loop-ref-pattern-inference.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/inference/need_type_info/for-loop-ref-pattern-inference.rs) |

</details>

<details><summary><code>layout</code>: 4 failing (pass tests 12 / 15 · compile-fail 12 / 13)</summary>

| kind | reason | tests | examples |
|---|---|---:|---|
| fail | accepted: no error reported | 1 | [normalization-failure.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/layout/normalization-failure.rs) |
| run | `…` doesn't implement `…` | 1 | [null-pointer-optimization.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/layout/null-pointer-optimization.rs) |
| run | run: panicked: assertion `…` failed | 1 | [null-pointer-optimization-sizes.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/layout/null-pointer-optimization-sizes.rs) |
| run | type annotations needed for `…` | 1 | [big-type-no-err.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/layout/big-type-no-err.rs) |

</details>

<details><summary><code>match</code>: 4 failing (pass tests 40 / 41 · compile-fail 43 / 46)</summary>

| kind | reason | tests | examples |
|---|---|---:|---|
| check | this variant has fields: use `…` or `…` | 1 | [enum-and-break-in-match-issue-41213.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/match/enum-and-break-in-match-issue-41213.rs) |
| fail, wrong line | cannot infer type parameter `…` | 1 | [match-unresolved-one-arm.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/match/match-unresolved-one-arm.rs) |
| fail, wrong line | mismatched types: expected `…`, found `…` | 1 | [match-tail-expr-never-type-error.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/match/match-tail-expr-never-type-error.rs) |
| fail, wrong line | pattern binding `…` is named the same as one of the variants of the type `…` (E0170) | 1 | [unreachable-pattern-if-variant-not-imported-19100.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/match/unreachable-pattern-if-variant-not-imported-19100.rs) |

</details>

<details><summary><code>mismatched_types</code>: 4 failing (compile-fail 77 / 81)</summary>

| kind | reason | tests | examples |
|---|---|---:|---|
| fail | accepted: no error reported | 2 | [mismatched-types-issue-126222.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/mismatched_types/mismatched-types-issue-126222.rs), [similar_paths_primitive.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/mismatched_types/similar_paths_primitive.rs) |
| fail, wrong line | cannot infer type parameter `…` | 2 | [issue-35030.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/mismatched_types/issue-35030.rs), [type-error-diagnostic-in-complex-return.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/mismatched_types/type-error-diagnostic-in-complex-return.rs) |

</details>

<details><summary><code>panics</code>: 4 failing (pass tests 5 / 9 · compile-fail 1 / 1)</summary>

| kind | reason | tests | examples |
|---|---|---:|---|
| run | run: panicked: explicit panic | 2 | [catch-unwind-bang.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/panics/catch-unwind-bang.rs), [panic-in-dtor-drops-fields.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/panics/panic-in-dtor-drops-fields.rs) |
| run | run: exit code N | 1 | [panic-recover-propagate.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/panics/panic-recover-propagate.rs) |
| run | run: panicked: once | 1 | [nested_panic_caught.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/panics/nested_panic_caught.rs) |

</details>

<details><summary><code>recursion</code>: 4 failing (pass tests 6 / 7 · compile-fail 15 / 18)</summary>

| kind | reason | tests | examples |
|---|---|---:|---|
| fail | accepted: no error reported | 2 | [issue-23122-1.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/recursion/issue-23122-1.rs), [issue-26548-recursion-via-normalize.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/recursion/issue-26548-recursion-via-normalize.rs) |
| fail, wrong line | cannot find attribute `…` in this scope | 1 | [recursion_limit/invalid-attribute-105700.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/recursion/recursion_limit/invalid-attribute-105700.rs) |
| run | cannot infer the return type of this closure; annotate it (`…`) | 1 | [future-stream-buffer-unordered-40003.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/recursion/future-stream-buffer-unordered-40003.rs) |

</details>

<details><summary><code>self</code>: 4 failing (pass tests 53 / 56 · compile-fail 38 / 39)</summary>

| kind | reason | tests | examples |
|---|---|---:|---|
| run | mismatched types: expected `…`, found `…` | 2 | [arbitrary_self_types_nested.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/self/arbitrary_self_types_nested.rs), [arbitrary_self_types_trait.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/self/arbitrary_self_types_trait.rs) |
| fail, wrong line | unsupported expression in constant | 1 | [arbitrary-self-from-method-substs-ice.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/self/arbitrary-self-from-method-substs-ice.rs) |
| run | unsupported cast `…` as `…` | 1 | [arbitrary_self_types_unsized_struct.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/self/arbitrary_self_types_unsized_struct.rs) |

</details>

<details><summary><code>union</code>: 4 failing (pass tests 25 / 27 · compile-fail 28 / 30)</summary>

| kind | reason | tests | examples |
|---|---|---:|---|
| check | unsupported expression in constant | 1 | [union-const-eval.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/union/union-const-eval.rs) |
| fail | accepted: no error reported | 1 | [projection-as-union-type-error-2.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/union/projection-as-union-type-error-2.rs) |
| fail, wrong line | the trait bound `…` is not satisfied (E0277) | 1 | [union-deref.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/union/union-deref.rs) |
| run | this trait cannot be derived for unions: `…` | 1 | [union-derive-rpass.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/union/union-derive-rpass.rs) |

</details>

<details><summary><code>allocator</code>: 3 failing (pass tests 2 / 3 · compile-fail 4 / 6)</summary>

| kind | reason | tests | examples |
|---|---|---:|---|
| fail | accepted: no error reported | 2 | [two-allocators2.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/allocator/two-allocators2.rs), [two-allocators3.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/allocator/two-allocators3.rs) |
| run | cannot find trait `…` | 1 | [dyn-compatible.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/allocator/dyn-compatible.rs) |

</details>

<details><summary><code>dyn-compatibility</code>: 3 failing (pass tests 8 / 9 · compile-fail 32 / 34)</summary>

| kind | reason | tests | examples |
|---|---|---:|---|
| check | mismatched types: expected `…`, found `…` | 1 | [multiple-supers-should-work.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/dyn-compatibility/multiple-supers-should-work.rs) |
| fail | accepted: no error reported | 1 | [assoc_type_bounds2.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/dyn-compatibility/assoc_type_bounds2.rs) |
| fail, wrong line | the trait bound `…` is not satisfied (E0277) | 1 | [supertrait-with-self-in-type-arg.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/dyn-compatibility/supertrait-with-self-in-type-arg.rs) |

</details>

<details><summary><code>hygiene</code>: 3 failing (pass tests 14 / 17 · compile-fail 10 / 10)</summary>

| kind | reason | tests | examples |
|---|---|---:|---|
| run | cannot find value `…` | 1 | [hygiene.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/hygiene/hygiene.rs) |
| run | cannot infer the type of this closure parameter; add a type annotation | 1 | [lambda-var-hygiene.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/hygiene/lambda-var-hygiene.rs) |
| run | identifier `…` is bound more than once in the same pattern (E0416) (found `…`) | 1 | [issue-29746.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/hygiene/issue-29746.rs) |

</details>

<details><summary><code>let-else</code>: 3 failing (pass tests 12 / 14 · compile-fail 22 / 23)</summary>

| kind | reason | tests | examples |
|---|---|---:|---|
| check | mismatched types: expected `…`, found `…` | 1 | [let-else-deref-coercion-annotated.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/let-else/let-else-deref-coercion-annotated.rs) |
| fail, wrong line | mismatched types: expected `…`, found `…` | 1 | [let-else-ref-bindings.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/let-else/let-else-ref-bindings.rs) |
| run | use of moved value: `…` (moved at N:N) | 1 | [let-else-bindings.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/let-else/let-else-bindings.rs) |

</details>

<details><summary><code>methods</code>: 3 failing (pass tests 27 / 27 · compile-fail 67 / 70)</summary>

| kind | reason | tests | examples |
|---|---|---:|---|
| fail | accepted: no error reported | 3 | [method-ambig-two-traits-cross-crate.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/methods/method-ambig-two-traits-cross-crate.rs), [rigid-alias-bound-is-not-inherent-2.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/methods/rigid-alias-bound-is-not-inherent-2.rs), [rigid-alias-bound-is-not-inherent-3.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/methods/rigid-alias-bound-is-not-inherent-3.rs) |

</details>

<details><summary><code>moves</code>: 3 failing (pass tests 10 / 10 · compile-fail 47 / 50)</summary>

| kind | reason | tests | examples |
|---|---|---:|---|
| fail | accepted: no error reported | 2 | [issue-34721.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/moves/issue-34721.rs), [region-var-in-moved-ty-issue-133118.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/moves/region-var-in-moved-ty-issue-133118.rs) |
| fail, wrong line | cannot infer type parameter `…`; use turbofish (`…`) or annotate the fn pointer type | 1 | [use-correct-generic-args-in-borrow-suggest.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/moves/use-correct-generic-args-in-borrow-suggest.rs) |

</details>

<details><summary><code>never_type</code>: 3 failing (pass tests 18 / 19 · compile-fail 19 / 21)</summary>

| kind | reason | tests | examples |
|---|---|---:|---|
| fail | accepted: no error reported | 2 | [fallback_change/defaulted-never-note.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/never_type/fallback_change/defaulted-never-note.rs), [fallback_change/fallback-closure-wrap.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/never_type/fallback_change/fallback-closure-wrap.rs) |
| run | no method `…` on type `…` | 1 | [regress/never-type-fallback-option.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/never_type/regress/never-type-fallback-option.rs) |

</details>

<details><summary><code>parallel-rustc</code>: 3 failing (pass tests 3 / 3 · compile-fail 10 / 13)</summary>

| kind | reason | tests | examples |
|---|---|---:|---|
| fail | accepted: no error reported | 1 | [nested-type-alias-cycle-issue-129911.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/parallel-rustc/nested-type-alias-cycle-issue-129911.rs) |
| fail, wrong line | the placeholder `…` is not allowed within types on item signatures for functions (E0121) | 1 | [variances-cycle-ice-154560.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/parallel-rustc/variances-cycle-ice-154560.rs) |
| fail, wrong line | this struct takes N fields | 1 | [default-trait-shadow-cycle-issue-151358.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/parallel-rustc/default-trait-shadow-cycle-issue-151358.rs) |

</details>

<details><summary><code>regions</code>: 3 failing (pass tests 95 / 97 · compile-fail 116 / 117)</summary>

| kind | reason | tests | examples |
|---|---|---:|---|
| fail | accepted: no error reported | 1 | [resolve-re-error-ice.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/regions/resolve-re-error-ice.rs) |
| run | `…` has no implementation for `…` | 1 | [regions-early-bound-trait-param.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/regions/regions-early-bound-trait-param.rs) |
| run | cannot find value `…` | 1 | [regions-mock-codegen.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/regions/regions-mock-codegen.rs) |

</details>

<details><summary><code>rust-2021</code>: 3 failing (pass tests 11 / 13 · compile-fail 5 / 6)</summary>

| kind | reason | tests | examples |
|---|---|---:|---|
| check | cannot find value `…` | 1 | [future-prelude-collision.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/rust-2021/future-prelude-collision.rs) |
| check | mismatched types: expected `…`, found `…` | 1 | [future-prelude-collision-turbofish.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/rust-2021/future-prelude-collision-turbofish.rs) |
| fail | accepted: no error reported | 1 | [future-prelude-collision-shadow.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/rust-2021/future-prelude-collision-shadow.rs) |

</details>

<details><summary><code>span</code>: 3 failing (pass tests 5 / 5 · compile-fail 82 / 85)</summary>

| kind | reason | tests | examples |
|---|---|---:|---|
| fail | accepted: no error reported | 2 | [macro-span-caller-replacement.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/span/macro-span-caller-replacement.rs), [send-is-not-static-std-sync.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/span/send-is-not-static-std-sync.rs) |
| fail, wrong line | the trait bound `…` is not satisfied (for `…`) (E0277) | 1 | [dropck-object-cycle.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/span/dropck-object-cycle.rs) |

</details>

<details><summary><code>statics</code>: 3 failing (pass tests 26 / 26 · compile-fail 15 / 18)</summary>

| kind | reason | tests | examples |
|---|---|---:|---|
| fail | accepted: no error reported | 3 | [extern-static-promotion-rejected.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/statics/extern-static-promotion-rejected.rs), [mutable_memory_validation.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/statics/mutable_memory_validation.rs), [read_before_init.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/statics/read_before_init.rs) |

</details>

<details><summary><code>structs</code>: 3 failing (pass tests 33 / 35 · compile-fail 50 / 51)</summary>

| kind | reason | tests | examples |
|---|---|---:|---|
| fail | accepted: no error reported | 1 | [struct-field-privacy.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/structs/struct-field-privacy.rs) |
| run | cannot find struct | 1 | [struct-path-associated-type-2.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/structs/struct-path-associated-type-2.rs) |
| run | run: panicked: This panic should happen. | 1 | [unit-like-struct-drop-run.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/structs/unit-like-struct-drop-run.rs) |

</details>

<details><summary><code>threads-sendsync</code>: 3 failing (pass tests 55 / 58 · compile-fail 1 / 1)</summary>

| kind | reason | tests | examples |
|---|---|---:|---|
| run | ranges can only be used directly in `…` loops here | 1 | [sync-send-iterators-in-libcore.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/threads-sendsync/sync-send-iterators-in-libcore.rs) |
| run | run: panicked: assertion failed: GLOBAL.load(__AtOrd_::Relaxed) == N | 1 | [tls-in-global-alloc.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/threads-sendsync/tls-in-global-alloc.rs) |
| run, timeout | timeout | 1 | [unwind-resource.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/threads-sendsync/unwind-resource.rs) |

</details>

<details><summary><code>type-inference</code>: 3 failing (pass tests 6 / 6 · compile-fail 13 / 16)</summary>

| kind | reason | tests | examples |
|---|---|---:|---|
| fail | accepted: no error reported | 1 | [unbounded-associated-type.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/type-inference/unbounded-associated-type.rs) |
| fail, wrong line | cannot infer type parameter `…` | 1 | [send-with-unspecified-type.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/type-inference/send-with-unspecified-type.rs) |
| fail, wrong line | type annotations needed for `…` | 1 | [issue-30225.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/type-inference/issue-30225.rs) |

</details>

<details><summary><code>uninhabited</code>: 3 failing (pass tests 4 / 6 · compile-fail 4 / 5)</summary>

| kind | reason | tests | examples |
|---|---|---:|---|
| check | cannot find type `…` | 1 | [unreachable.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/uninhabited/unreachable.rs) |
| fail | accepted: no error reported | 1 | [uninhabited-pin-field.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/uninhabited/uninhabited-pin-field.rs) |
| run | run: panicked: catch this | 1 | [uninhabited-transparent-return-abi.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/uninhabited/uninhabited-transparent-return-abi.rs) |

</details>

<details><summary><code>unsized</code>: 3 failing (pass tests 11 / 13 · compile-fail 27 / 28)</summary>

| kind | reason | tests | examples |
|---|---|---:|---|
| check | cannot transmute between types of different sizes, or dependently-sized types (E0512): `…` (N bits) to `…` (N bits) | 1 | [issue-40231-2.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/unsized/issue-40231-2.rs) |
| check | mismatched types: expected `…`, found `…` | 1 | [issue-75899-but-gats.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/unsized/issue-75899-but-gats.rs) |
| fail | accepted: no error reported | 1 | [issue-30355.rs](https://github.com/rust-lang/rust/blob/0ef1bc386059596dada8fb65b50425aab2ea637a/tests/ui/unsized/issue-30355.rs) |

</details>
<!-- /auto:failures -->
