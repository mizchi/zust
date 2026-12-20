# Reports

Work log of zustc / zust-analyzer, in date order. Numbers are as of each report's date.
Japanese versions are in [../ja/reports/](../ja/reports/README.md).

| date | report |
|---|---|
| 2026-11-14 | [Survey notes: blaze / relax / wild](2026-11-14-01-blaze-relax-wild-survey.md) |
| 2026-11-15 | [Incremental builds of generated programs (N = 1000 / 5000)](2026-11-15-01-incremental-bench.md) |
| 2026-11-15 | [Comparison with rustc (as of 2026-11-15, after adding overflow checks, panic messages, etc.)](2026-11-15-02-vs-rustc.md) |
| 2026-11-15 | [Disk usage of incremental builds](2026-11-15-03-incremental-disk-usage.md) |
| 2026-11-15 | [Comparison with the real rustc (`python3 bench/vs_rustc.py`)](2026-11-15-04-vs-real-rustc.md) |
| 2026-11-15 | [Making strings and sort faster with `-O`](2026-11-15-05-strings-sort-opt.md) |
| 2026-11-15 | [matmul and sieve with `-O`, generics and monomorphization](2026-11-15-06-matmul-sieve-generics.md) |
| 2026-11-15 | [Toward std coverage (self-hosting stage 1: zustc's own lexer)](2026-11-15-07-selfhost-01-lexer.md) |
| 2026-11-15 | [Self-hosting stage 2: enc.rs + fxhash.rs](2026-11-15-08-selfhost-02-enc-fxhash.md) |
| 2026-11-15 | [Self-hosting stage 3: prelude.rs](2026-11-15-09-selfhost-03-prelude.md) |
| 2026-11-15 | [Self-hosting stage 4: link.rs + testgen.rs](2026-11-15-10-selfhost-04-link-testgen.md) |
| 2026-11-15 | [Self-hosting stage 5: elfz.rs](2026-11-15-11-selfhost-05-elfz.md) |
| 2026-11-15 | [Self-hosting stage 6: macros.rs](2026-11-15-12-selfhost-06-macros.md) |
| 2026-11-15 | [Self-hosting stage 7: own parser (groundwork for moving away from syn)](2026-11-15-13-selfhost-07-own-parser.md) |
| 2026-11-15 | [Self-hosting stage 8: moving closure analysis to the own syntax tree](2026-11-15-14-selfhost-08-closure-analysis.md) |
| 2026-11-15 | [Current status (2026-11-15, `python3 bench/vs_rustc.py`)](2026-11-15-15-status.md) |
| 2026-11-15 | [Things learned along the way](2026-11-15-16-lessons.md) |
| 2026-11-15 | [What regression monitoring caught](2026-11-15-17-regression-catches.md) |
| 2026-11-16 | [Self-hosting stage 9: splitting out the type part of front.rs, and module namespaces](2026-11-16-01-selfhost-09-front-types-modules.md) |
| 2026-11-16 | [Self-hosting stage 10: moving item summaries to our own syntax tree](2026-11-16-02-selfhost-10-item-summary.md) |
| 2026-11-16 | [Self-hosting stage 11: separating the Program tables from syn](2026-11-16-03-selfhost-11-program-tables.md) |
| 2026-11-16 | [Self-hosting stage 12: moving const evaluation to our own syntax tree](2026-11-16-04-selfhost-12-consteval.md) |
| 2026-11-16 | [Self-hosting stage 13: separating path lookup from syn](2026-11-16-05-selfhost-13-path-lookup.md) |
| 2026-11-16 | [Self-hosting stage 14: splitting out the type inference unifier](2026-11-16-06-selfhost-14-unifier.md) |
| 2026-11-16 | [Self-hosting stage 15: moving type inference to our own syntax tree](2026-11-16-07-selfhost-15-type-inference.md) |
| 2026-11-16 | [Self-hosting stage 16: the foundation of a backend to replace Cranelift](2026-11-16-08-selfhost-16-backend-base.md) |
| 2026-11-16 | [Self-hosting stage 17: building programs through a path that uses neither syn nor Cranelift](2026-11-16-09-selfhost-17-no-syn-cranelift.md) |
| 2026-11-16 | [Self-hosting stage 18: moving codegen.rs to our own syntax tree and minclif (acg / driver2)](2026-11-16-10-selfhost-18-acg-driver2.md) |
| 2026-11-16 | [Self-hosting stage 19: compiling zustc (the path without syn and Cranelift) with zustc](2026-11-16-11-selfhost-19-self-compile.md) |
| 2026-11-16 | [Source positions in our own syntax tree](2026-11-16-12-ast-source-positions.md) |
| 2026-11-16 | [Cache and parallelization in driver2](2026-11-16-13-driver2-cache-parallel.md) |
| 2026-11-16 | [Multiple files and multiple crates (`zustc build <workspace>`)](2026-11-16-14-multi-crate-build.md) |
| 2026-11-16 | [Speeding up the first half (front) of the self-hosted compiler](2026-11-16-15-front-speedup.md) |
| 2026-11-16 | [Inlining small functions (driver2 `-O`)](2026-11-16-16-inlining.md) |
| 2026-11-16 | [Register allocation in minclif](2026-11-16-17-minclif-regalloc.md) |
| 2026-11-16 | [Placing fields of stack structs in registers (minclif)](2026-11-16-18-minclif-struct-fields-in-regs.md) |
| 2026-11-16 | [A Cranelift backend for driver2 (compared with minclif)](2026-11-16-19-driver2-cranelift-backend.md) |
| 2026-11-16 | [Removing the first driver (syn + Cranelift)](2026-11-16-20-remove-first-driver.md) |
| 2026-11-16 | [Building small real-world crates (`cratebench/`)](2026-11-16-21-cratebench.md) |
| 2026-11-16 | [Multiple crates with many dependencies (`bench/deps_bench.py`)](2026-11-16-22-deps-bench.md) |
| 2026-11-17 | [Faster compilation of functions on the Cranelift path (2026-11-17)](2026-11-17-01-cranelift-compile-speed.md) |
| 2026-11-17 | [Smaller IR passed to Cranelift (2026-11-17)](2026-11-17-02-cranelift-smaller-ir.md) |
| 2026-11-17 | [Stop check at type checking to make the LSP faster (2026-11-17)](2026-11-17-03-check-stops-at-typeck.md) |
| 2026-11-17 | [Incremental preprocessing per item (2026-11-17)](2026-11-17-04-incremental-prep.md) |
| 2026-11-17 | [Incremental cache keys and read-back for check (2026-11-17)](2026-11-17-05-check-cache-diff.md) |
| 2026-11-17 | [LSP symbol search (2026-11-17)](2026-11-17-06-lsp-symbol-search.md) |
| 2026-11-17 | [LSP comparison: rust-analyzer / rust-glancer (2026-11-17, `python3 bench/lsp_compare.py --cold`)](2026-11-17-07-lsp-vs-rust-analyzer-glancer.md) |
| 2026-11-17 | [LSP feature comparison (2026-11-17, `python3 bench/lsp_parity.py`)](2026-11-17-08-lsp-parity.md) |
| 2026-11-17 | [LSP go to definition and references (2026-11-17)](2026-11-17-09-lsp-definition-references.md) |
| 2026-11-17 | [LSP hover and completion, and memory for large workspaces (2026-11-17)](2026-11-17-10-lsp-hover-completion-memory.md) |
| 2026-11-17 | [Split the LSP out of zustc (2026-11-17)](2026-11-17-11-split-lsp.md) |
| 2026-11-17 | [Closing the remaining references mismatches (2026-11-17)](2026-11-17-12-references-mismatches.md) |
| 2026-11-17 | [Mutation testing (cargo-mutants, 2026-11-17)](2026-11-17-13-mutation-testing.md) |
| 2026-11-17 | [Killing the missed mutants in ide (2026-11-17)](2026-11-17-14-ide-missed-mutants.md) |
| 2026-11-18 | [Add rename / signatureHelp / documentHighlight to the LSP (2026-11-18)](2026-11-18-01-lsp-rename-signature-highlight.md) |
| 2026-11-18 | [Closing the remaining differences from rust-analyzer: cfg, rename of trait impls, signatureHelp (2026-11-18)](2026-11-18-02-ra-diffs-cfg-rename-signature.md) |
| 2026-11-18 | [Widening the LSP comparison and closing the remaining differences (2026-11-18)](2026-11-18-03-lsp-parity-wider.md) |
| 2026-11-18 | [Closing gaps in type inference (2026-11-18)](2026-11-18-04-type-inference-gaps.md) |
| 2026-11-18 | [Closing the gap in references of std methods (2026-11-18)](2026-11-18-05-std-method-references.md) |
| 2026-11-18 | [Closing the remaining differences from rust-analyzer in TODO.md](2026-11-18-06-remaining-differences.md) |
| 2026-11-18 | [rustc's own UI tests as a specification suite](2026-11-18-07-rustc-ui-tests.md) |
| 2026-11-18 | [Borrow checking without MIR](2026-11-18-08-borrow-checking.md) |
| 2026-11-18 | [Raising tests/ui compatibility while tracking the KPIs](2026-11-18-09-compat-with-kpis.md) |
| 2026-11-19 | [Formal models and bounded proofs: borrow checking, the thread model, the allocator](2026-11-19-01-formal-models.md) |
| 2026-11-20 | [Fixing what the formal models found: the borrow checker giving up, Vec overflow and allocation failure, the cache's tmp file](2026-11-20-01-formal-fixes.md) |
| 2026-11-20 | [`std::thread` as green threads](2026-11-20-02-green-threads.md) |
| 2026-11-20 | [Benchmarks in the shapes of application code](2026-11-20-03-bench-patterns.md) |
| 2026-11-21 | [Security regression tests from Rust's CVEs, the same patterns elsewhere, and a wasm sandbox](2026-11-21-01-security-cves.md) |
| 2026-11-21 | [RefCell's borrow flag and guards, and when temporaries are dropped](2026-11-21-02-refcell-guards.md) |
| 2026-11-21 | [Can zustc build dioxus and leptos for wasm32?](2026-11-21-03-ui-frameworks-wasm.md) |
| 2026-11-21 | [zago M0: Cargo packages built with zustc](2026-11-21-04-zago-m0.md) |
| 2026-11-20 | [Region (lifetime) checking: approach and steps (issue #1)](2026-11-20-01-region-check.md) |
| 2026-11-21 | [Region (lifetime) checking, part 2: what the first version left out](2026-11-21-05-region-check-2.md) |
| 2026-11-21 | [Region (lifetime) checking, part 3: closures, loans that outlive the function, lints](2026-11-21-06-region-check-3.md) |
| 2026-11-21 | [Region (lifetime) checking, part 4: generic functions nothing calls](2026-11-21-07-region-check-4.md) |
| 2026-11-22 | [Region (lifetime) checking, part 5: a type parameter's region](2026-11-22-01-region-check-5.md) |
| 2026-11-22 | [Region (lifetime) checking, part 6: placeholders' regions everywhere, and the borrow check's mutability](2026-11-22-02-region-check-6.md) |
| 2026-11-22 | [Region (lifetime) checking, part 7: control flow, temporaries and what prelude methods return](2026-11-22-03-region-check-7.md) |
| 2026-11-22 | [zago M1: build scripts, `env!`, and proc-macro stubs](2026-11-22-04-zago-build-scripts.md) |
| 2026-11-22 | [Region (lifetime) checking, part 8: stores through `&mut`, moves out of what cannot be moved, and tuning](2026-11-22-05-region-check-8.md) |
| 2026-11-22 | [Region (lifetime) checking, part 9: block tails, match guards, destructors, and items in fn bodies](2026-11-22-06-region-check-9.md) |
| 2026-11-22 | [Region (lifetime) checking, part 10: closures' captures, guards, patterns, implicit reborrows, and `'static` instances](2026-11-22-07-region-check-10.md) |
| 2026-11-22 | [W0: wasm-bindgen-shared for wasm32, with zago](2026-11-22-08-wasm-bindgen-shared-wasm32.md) |
| 2026-11-22 | [Region (lifetime) checking, part 11: match tails, tail temporaries, closures' bodies, lifetimes written in paths, and trait objects' receivers](2026-11-22-08-region-check-11.md) |
| 2026-11-22 | [Region (lifetime) checking, part 12: shared derefs, closures' escapes and reborrows, annotated patterns, and impls' signatures](2026-11-22-09-region-check-12.md) |
| 2026-11-23 | [Region (lifetime) checking, part 13: impls' headers, `&mut` moves and reborrows, two-phase borrows, closures' `'static` annotations, and the mismatched_lifetime_syntaxes lint](2026-11-23-01-region-check-13.md) |
| 2026-11-23 | [Region (lifetime) checking, part 14: `impl Trait` results' captures, closures' `T: 'static`, two-phase borrows through a local, and `ref` rest patterns](2026-11-23-02-region-check-14.md) |
| 2026-11-23 | [Region (lifetime) checking, part 15: slice patterns, closures' whole-variable captures, `copied` iterators, edition 2024 block tails, `unused_mut`, and GAT parameters](2026-11-23-03-region-check-15.md) |
| 2026-11-23 | [Region (lifetime) checking, part 16: deref coercions, block values and guards that outlive a block's locals, `&mut` arguments, and temporaries' places](2026-11-23-04-region-check-16.md) |
| 2026-11-23 | [Test time: where it goes, what was cut, and a nextest-like `zago test`](2026-11-23-05-test-time.md) |
| 2026-11-23 | [Region (lifetime) checking, part 17: raw pointers, `DerefMut` receivers, scrutinee and loop temporaries, and false errors of indexing, dispatch and turbofish inference](2026-11-23-06-region-check-17.md) |
| 2026-11-23 | [Region (lifetime) checking, part 18: let extension through constructors, closure capture reborrows, trait objects' drops, `&mut` moved by value, and a scrutinee's drop per arm](2026-11-23-07-region-check-18.md) |
| 2026-11-23 | [Survey: the Rust compiler's frontier (November 2026), and what zustc takes from it](2026-11-23-08-rust-frontier-survey.md) |
| 2026-11-24 | [Region (lifetime) checking, part 19: closures' calls and requirements, fn items as higher-ranked fn pointers, impl constants' lifetimes](2026-11-24-01-region-check-19.md) |
| 2026-11-24 | [`check` in forked children (#101)](2026-11-24-02-parallel-check.md) |
| 2026-11-24 | [The borrow check toward Polonius Alpha (#1)](2026-11-24-03-polonius-alpha.md) |
| 2026-11-24 | [Region (lifetime) checking, part 20: closures against the regions their bounds bind, boxed closures' signatures, captured locals' regions, what a closure's calls borrow](2026-11-24-04-region-check-20.md) |
| 2026-11-24 | [Region (lifetime) checking, part 21: fn items coerced to fn pointers, deref coercions through shared references, `ref mut` bindings of annotated lets](2026-11-24-05-region-check-21.md) |
| 2026-11-24 | [Trait solving, first step: an impl's bounds as nested goals (#2)](2026-11-24-06-impl-bounds-nested-goals.md) |
| 2026-11-24 | [Trait solving, step 1: a goal's answer is yes, maybe or no (#2)](2026-11-24-07-goal-certainty.md) |
| 2026-11-24 | [Region (lifetime) checking, part 22: projections' associated types in annotations and parameters, closures cast from a local](2026-11-24-08-region-check-22.md) |
| 2026-11-24 | [Region (lifetime) checking, part 23: placeholders against regions from outside, a placeholder's bound's type arguments, diverging initializers, type aliases with a parameter twice](2026-11-24-09-region-check-23.md) |
| 2026-11-24 | [Region (lifetime) checking, part 24: a struct's 'static bound in a generic fn's types, `mut` bindings under a by-reference default binding mode, the outlives of the impl a projection selects](2026-11-24-10-region-check-24.md) |
| 2026-11-24 | [Region (lifetime) checking, part 25: placeholders' associated types, a path's type arguments referring to a placeholder, a callee's bound met by the caller's where clause, an impl's associated type against its trait's bound](2026-11-24-11-region-check-25.md) |
| 2026-11-24 | [Region (lifetime) checking, part 26: a `&mut` passed as a `&`, reborrows at coercion sites, call arguments' reborrows, a `&mut` in an aggregate](2026-11-24-12-region-check-26.md) |
| 2026-11-24 | [Region (lifetime) checking, part 27: two-phase argument reborrows, `ptr::swap` of raw pointers, a placeholder's associated type through its bound's method](2026-11-24-13-region-check-27.md) |
| 2026-11-24 | [Region (lifetime) checking, part 28: the type arguments of generic trait objects, bare trait objects before 2021, E0223](2026-11-24-14-region-check-28.md) |
| 2026-11-24 | [Trait solving, step 3: projections as normalizes-to goals (#2)](2026-11-24-15-projection-goals.md) |
| 2026-11-25 | [Region (lifetime) checking, part 29: temporaries whose drop uses what they borrow, the scopes that end them, a returned temporary's E0515](2026-11-25-01-region-check-29.md) |
| 2026-11-25 | [Region (lifetime) checking, part 30: a by-value binding's move at its arm, outlives bounds on types, a trait's own bound for an object's lifetime, `self: Box<Self>` on a temporary](2026-11-25-02-region-check-30.md) |
| 2026-11-25 | [Region (lifetime) checking, part 31: errors in closures at the closure, a const's block that borrows its own local, moves out of a temporary scrutinee, the use rustc reports of a moved value, a block's value read before its drops](2026-11-25-03-region-check-31.md) |
| 2026-11-25 | [Region (lifetime) checking, part 32: a shared reference a closure uses through a deref, held by value; closure patterns that test nothing; E0596 for `&mut &T`; more of const initializers](2026-11-25-04-region-check-32.md) |
| 2026-11-25 | [Region (lifetime) checking, part 33: `ref mut` through a `&`, moves out of what a reference gives, a guard's bindings, `Box` and `Pin` receivers, a closure returned from a local, borrows held in returned aggregates](2026-11-25-05-region-check-33.md) |
| 2026-11-23 | [A trait solver for the program's traits, modeled and proved in Lean first](2026-11-23-04-trait-solver.md) |
| 2026-11-23 | [The trait solver, part 2: coherence, supertraits, dyn coercions, impl selection, auto traits](2026-11-23-05-trait-solver-2.md) |
| 2026-11-23 | [The trait solver, part 3: associated types](2026-11-23-06-trait-solver-3.md) |
| 2026-11-23 | [The trait solver, part 4: fewer false errors](2026-11-23-07-trait-solver-4.md) |
| 2026-11-24 | [The trait solver, part 5: the rest of the list](2026-11-24-01-trait-solver-5.md) |
| 2026-11-24 | [False "mismatched types" on valid code: literals, generic arguments, coercions](2026-11-24-02-inference-coercions.md) |
| 2026-11-24 | [False errors on valid code, part 2: least upper bounds, trait parameters, a lint](2026-11-24-03-inference-coercions-2.md) |
| 2026-11-24 | [Structs with an unsized tail (`&Foo<[T]>`)](2026-11-24-04-dst-struct-tails.md) |
| 2026-11-24 | [Structs with an unsized tail, part 2: `dyn` tails, `size_of_val`, boxes](2026-11-24-05-dst-dyn-tails.md) |
| 2026-11-25 | [Region (lifetime) checking, part 34: `impl Trait + 'static` arguments, `'static` bounds of fields' types, what a `Cell` stores, a value's drop that sees a loan of itself](2026-11-25-06-region-check-34.md) |
| 2026-11-25 | [Region (lifetime) checking, part 35: the drop of a type that holds no reference](2026-11-25-07-region-check-35.md) |
| 2026-11-25 | [Region (lifetime) checking, part 36: `x @ sub` patterns, items in constant initializers, `Fn` parameters boxed as trait objects, lifetime bounds of impl methods](2026-11-25-08-region-check-36.md) |
| 2026-11-25 | [`Sized`: where only a sized type may be (E0277)](2026-11-25-09-sized.md) |
| 2026-11-25 | [Region (lifetime) checking, part 37: impl where clauses through the header, closures passed by reference, `mut rest @ ..`](2026-11-25-10-region-check-37.md) |
| 2026-11-26 | [Region (lifetime) checking, part 38: methods of impls for trait objects, and the `'static` they require](2026-11-26-01-region-check-38.md) |
| 2026-11-26 | [Region (lifetime) checking, part 39: dyn Error's `is`, lets assigned through a deref, closures held as fn pointers, and trait methods' elided results](2026-11-26-02-region-check-39.md) |
| 2026-11-26 | [Region (lifetime) checking, part 40: OnceCell, the well-formedness of values built by constructors, generic fns that are called, and elided lifetimes in a receiver's self type](2026-11-26-03-region-check-40.md) |
| 2026-11-27 | [`std::thread` as OS threads](2026-11-27-01-native-threads.md) |
| 2026-11-27 | [rustc's thread tests on OS threads: `thread::Builder`, `recv_timeout`, `park_timeout`, `Barrier`, closures that are Sync through what they borrow](2026-11-27-02-threads-ui.md) |
| 2026-11-27 | [Trait objects keep their auto traits: `dyn Tr + Send` / `+ Sync`](2026-11-27-03-dyn-auto-traits.md) |
| 2026-11-27 | [Region (lifetime) checking, part 41: Drop impls that specialize or require more than their type, and `ref` bindings of owned places](2026-11-27-04-region-check-41.md) |
| 2026-11-28 | [Region (lifetime) checking, part 42: the Drop check's trait headers and equation values, and the invariance of a trait object's arguments in `let _`](2026-11-28-01-region-check-42.md) |
| 2026-11-28 | [Region (lifetime) checking, part 43: the trait obligations of calls, and the placeholders of their binders (higher-ranked bounds, 1)](2026-11-28-02-region-check-43.md) |
| 2026-11-28 | [Region (lifetime) checking, part 44: placeholders' universes and outlives, and the binders of fn pointer types in trait obligations (higher-ranked bounds, 2)](2026-11-28-03-region-check-44.md) |
| 2026-11-28 | [Region (lifetime) checking, part 45: the subtyping of higher-ranked fn pointer types (higher-ranked bounds, 3)](2026-11-28-04-region-check-45.md) |
| 2026-11-28 | [Region (lifetime) checking, part 46: higher-ranked bounds in generic bodies, an impl's `T: 'a` under a binder, and shorthand projections of higher-ranked bounds (higher-ranked bounds, 4)](2026-11-28-05-region-check-46.md) |
| 2026-11-28 | [Region (lifetime) checking, part 47: the binders of bounds: `impl` types that capture a binder's lifetime, nested quantification and the binder's place (higher-ranked bounds, 5)](2026-11-28-06-region-check-47.md) |
| 2026-11-28 | [Region (lifetime) checking, part 48: fn pointer types written through type aliases (higher-ranked bounds, 6)](2026-11-28-07-region-check-48.md) |
| 2026-11-29 | [Region (lifetime) checking, part 49: fn pointer values whose type inference gives, in trait obligations (higher-ranked bounds, 7)](2026-11-29-01-region-check-49.md) |
| 2026-11-29 | [Region (lifetime) checking, part 50: the identity of the lifetimes a fn pointer type binds (higher-ranked bounds, 8)](2026-11-29-02-region-check-50.md) |
| 2026-11-29 | [Region (lifetime) checking, part 51: qualified paths, closure parameters and generic fns against higher-ranked types (higher-ranked bounds, 9)](2026-11-29-03-region-check-51.md) |
| 2026-11-29 | [Region (lifetime) checking, part 52: associated types of a binder in fields, and where clauses no region proves (higher-ranked bounds, 10)](2026-11-29-04-region-check-52.md) |
| 2026-11-29 | [Region (lifetime) checking, part 53: methods of impls for references and of where clauses on references, in generic bodies (higher-ranked bounds, 11)](2026-11-29-05-region-check-53.md) |
| 2026-11-29 | [Region (lifetime) checking, part 54: the scope of a binder in a where clause's type, and generic fns as higher-ranked fn pointers (higher-ranked bounds, 12)](2026-11-29-06-region-check-54.md) |
| 2026-11-29 | [Region (lifetime) checking, part 55: closure parameters written with another type than the bound gives them (higher-ranked bounds, 13)](2026-11-29-07-region-check-55.md) |
| 2026-11-29 | [Region (lifetime) checking, part 56: impls for references against a generic body's bounds, generic fns as higher-ranked trait objects (higher-ranked bounds, 14)](2026-11-29-08-region-check-56.md) |
| 2026-11-29 | [Region (lifetime) checking, part 57: generic supertraits through trait objects, impls told apart by the trait's arguments (higher-ranked bounds, 15)](2026-11-29-09-region-check-57.md) |
| 2026-11-29 | [Region (lifetime) checking, part 58: lifetime arguments of calls, late-bound and early-bound lifetimes (higher-ranked bounds, 16)](2026-11-29-10-region-check-58.md) |
| 2026-11-29 | [Region (lifetime) checking, part 59: type aliases' lifetime arguments, generic fns for higher-ranked bounds in generic bodies (higher-ranked bounds, 17)](2026-11-29-11-region-check-59.md) |
| 2026-11-30 | [Region (lifetime) checking, part 60: methods of slice impls on arrays, constants of impls through their traits' lifetimes (higher-ranked bounds, 18)](2026-11-30-01-region-check-60.md) |
| 2026-11-30 | [Region (lifetime) checking, part 61: the trait a qualified projection of a type parameter needs, generic fns with instances checked for 'static (higher-ranked bounds, 19)](2026-11-30-02-region-check-61.md) |
| 2026-11-30 | [Region (lifetime) checking, part 62: impls for fn pointer types and the lifetimes their types bind, a callee's where clause no caller proves (higher-ranked bounds, 20)](2026-11-30-03-region-check-62.md) |
| 2026-11-30 | [Region (lifetime) checking, part 63: a trait's where clauses on its associated types, higher-ranked ones too, held by each impl; std trait methods through a type's path (higher-ranked bounds, 21)](2026-11-30-04-region-check-63.md) |
| 2026-11-30 | [Region (lifetime) checking, part 64: a lifetime a fn pointer type binds in its result only (E0581), impls for fn pointer types told apart by what their types bind (higher-ranked bounds, 22)](2026-11-30-05-region-check-64.md) |
| 2026-11-30 | [Region (lifetime) checking, part 65: the lifetimes a struct hides among a fn type's inputs (E0106), items of a type with fn pointer type arguments by their binders (E0599), associated types named without a trait (E0223) (higher-ranked bounds, 23)](2026-11-30-06-region-check-65.md) |
| 2026-11-30 | [Region (lifetime) checking, part 66: the traits qualified projections in impl headers need, through type aliases, trait where clauses a bound must give, and the types bounds write under no binder (higher-ranked bounds, 24)](2026-11-30-07-region-check-66.md) |
| 2026-11-30 | [Region (lifetime) checking, part 67: anonymous lifetimes through projections in fn types (E0582, E0581), lifetimes of generic associated types' bindings (E0261) (higher-ranked bounds, 25)](2026-11-30-08-region-check-67.md) |
| 2026-11-30 | [Region (lifetime) checking, part 68: a binder's lifetime named only in projections among the inputs (E0582, E0581), where clauses on the program's types (E0277) (higher-ranked bounds, 26)](2026-11-30-09-region-check-68.md) |
| 2026-11-30 | [Region (lifetime) checking, part 69: where clauses of traits and structs on concrete types that no impl can meet (E0277) (higher-ranked bounds, 27)](2026-11-30-10-region-check-69.md) |
| 2026-11-30 | [Region (lifetime) checking, part 70: branches of fn pointer types that bind their lifetimes differently, with no least upper bound (E0308) (higher-ranked bounds, 28)](2026-11-30-11-region-check-70.md) |
| 2026-11-30 | [Region (lifetime) checking, part 71: the result type of a call well formed at the caller (E0597, E0716), fn pointer types' binders kept through a `let` and a path's type arguments (E0308), where clauses under binders and of derived traits (E0277), `dyn Any`'s downcasts (higher-ranked bounds, 29)](2026-11-30-12-region-check-71.md) |
| 2026-11-30 | [Region (lifetime) checking, part 72: closures' and fn items' arguments against the prelude's and generic bounds (E0631) (higher-ranked bounds, 30)](2026-11-30-13-region-check-72.md) |
| 2026-11-30 | [Region (lifetime) checking, part 73: an array's receiver of a slice method borrowed (E0506, E0597, E0700), two closure-trait bounds of other signatures (E0631) (higher-ranked bounds, 31)](2026-11-30-14-region-check-73.md) |
| 2026-11-30 | [Region (lifetime) checking, part 74: a projection's self type outlives 'static where every impl asks it (E0597), the result of a method of an impl for a primitive borrows its receiver (higher-ranked bounds, 32)](2026-11-30-15-region-check-74.md) |
| 2026-11-30 | [Region (lifetime) checking, part 75: unsized elements under fn pointer binders (E0277), the loans of receivers of methods of impls for primitives reached through `&mut` (E0499, E0506), fn pointer self types of projections that no impl binds alike (higher-ranked bounds, 33)](2026-11-30-16-region-check-75.md) |
| 2026-12-01 | [Region (lifetime) checking, part 76: the implied bounds of an impl header with its projections normalized (E0491) (higher-ranked bounds, 34)](2026-12-01-01-region-check-76.md) |
| 2026-12-01 | [Region (lifetime) checking, part 77: trait object coercions in generic bodies proved by the parameters' bounds (E0277), closures' captures of type parameters bounded by 'static (higher-ranked bounds, 35)](2026-12-01-02-region-check-77.md) |
| 2026-12-01 | [Region (lifetime) checking, part 78: holes of fn pointer annotations inferred from their uses (higher-ranked bounds, 36)](2026-12-01-03-region-check-78.md) |
| 2026-12-01 | [Region (lifetime) checking, part 79: integer literals through where clauses on references, receivers under more references than an impl for `&X`, captures confined to closures (higher-ranked bounds, 37)](2026-12-01-04-region-check-79.md) |
| 2026-12-01 | [Region (lifetime) checking, part 80: 'static through supertraits and trait object arguments at calls, projections in the fields of structs and enums (higher-ranked bounds, 38)](2026-12-01-05-region-check-80.md) |
| 2026-12-01 | [Region (lifetime) checking, part 81: default object lifetimes of impl headers, default methods of impls for Boxes (higher-ranked bounds, 39)](2026-12-01-06-region-check-81.md) |
| 2026-12-01 | [Region (lifetime) checking, part 82: the hidden types of `impl Trait` results capture only the lifetimes of their bounds (E0700), the written lifetimes of trait object type arguments (higher-ranked bounds, 40)](2026-12-01-07-region-check-82.md) |
| 2026-12-01 | [Region (lifetime) checking, part 83: the default object lifetime of an impl header's trait argument at calls of the trait's default methods (E0521), associated type values well formed by their impl headers (E0478) (higher-ranked bounds, 41)](2026-12-01-08-region-check-83.md) |
| 2026-12-01 | [Region (lifetime) checking, part 84: projections of higher-ranked bounds told apart by their lifetimes (higher-ranked bounds, 42)](2026-12-01-09-region-check-84.md) |
| 2026-12-01 | [Region (lifetime) checking, part 85: a nested impl Trait in a higher-ranked binding that captures the binder's lifetime (higher-ranked bounds, 43)](2026-12-01-10-region-check-85.md) |
| 2026-12-01 | [Region (lifetime) checking, part 86: where clauses of impls on types under binders of their own (higher-ranked bounds, 44)](2026-12-01-11-region-check-86.md) |
| 2026-12-01 | [Region (lifetime) checking, part 87: higher-ranked bounds of impl Trait results, where clauses of fns under binders of their own, unsafe fns as closures (higher-ranked bounds, 45)](2026-12-01-12-region-check-87.md) |
| 2026-12-01 | [Region (lifetime) checking, part 88: a GAT's `where Self: 'a` under a binder asks 'static of the type (higher-ranked bounds, 46)](2026-12-01-13-region-check-88.md) |
| 2026-12-01 | [Region (lifetime) checking, part 89: where clauses of methods under binders of their own, GAT where clauses under fn pointer binders and at closures (higher-ranked bounds, 47)](2026-12-01-14-region-check-89.md) |
| 2026-12-01 | [Region (lifetime) checking, part 90: method calls of impls with where clauses under binders, trait objects and GAT shorthands under binders, well-formedness of impl associated types, closure parameters and lets (higher-ranked bounds, 48)](2026-12-01-15-region-check-90.md) |
| 2026-12-01 | [Region (lifetime) checking, part 91: GAT bounds under binders against impl values, references to fn items cast to fn pointers, ambiguous projections at their place (higher-ranked bounds, 49)](2026-12-01-16-region-check-91.md) |
| 2026-12-01 | [Region (lifetime) checking, part 92: unused parentheses around types, and the binders they keep (higher-ranked bounds, 50)](2026-12-01-17-region-check-92.md) |
| 2026-12-01 | [Region (lifetime) checking, part 93: errors of constants' and statics' values at their place, GAT lifetimes bounded by 'static (higher-ranked bounds, 51)](2026-12-01-18-region-check-93.md) |
| 2026-12-01 | [Region (lifetime) checking, part 94: impls of GATs bounded by 'static, supertraits implemented for other lifetimes, where clauses on projections whose impl asks an outlives (higher-ranked bounds, 52)](2026-12-01-19-region-check-94.md) |
| 2026-12-01 | [Region (lifetime) checking, part 95: GAT values against their declarations' lifetime bounds, where clauses an impl's GAT must repeat, lifetimes only an impl Trait result names (higher-ranked bounds, 53)](2026-12-01-20-region-check-95.md) |
| 2026-12-01 | [Region (lifetime) checking, part 96: false lifetime errors of real crates (implied bounds of Self, Self::X of trait impls, captures of closures) (higher-ranked bounds, 54)](2026-12-01-21-region-check-96.md) |
| 2026-12-01 | [Region (lifetime) checking, part 97: false borrow errors of real crates (copies out of matched references, Copy captures, moves past shared borrows, two-phase reborrows) (higher-ranked bounds, 55)](2026-12-01-22-region-check-97.md) |
| 2026-12-01 | [Region (lifetime) checking, part 98: false move and borrow errors of real crates (Iterator methods of &mut type parameters in macros, closures that copy items out, NonNull is Copy) (higher-ranked bounds, 56)](2026-12-01-23-region-check-98.md) |
| 2026-12-01 | [Region (lifetime) checking, part 99: false borrow errors of real crates (raw pointers of temporaries, closures in generic structs, field captures, copies out of Deref) and borrows returned through Deref (higher-ranked bounds, 57)](2026-12-01-24-region-check-99.md) |
| 2026-12-01 | [Region (lifetime) checking, part 100: false borrow errors of real crates (reborrows through &mut &'a [u8], deref-only captures, derived clones of places) and missed returns (higher-ranked bounds, 58)](2026-12-01-25-region-check-100.md) |
| 2026-12-01 | [Region (lifetime) checking, part 101: type parameters of fn pointer types solved by closures, under binders too (normalize-under-binder/issue-62529-2) (higher-ranked bounds, 59)](2026-12-01-26-region-check-101.md) |
| 2026-12-01 | [Region (lifetime) checking, part 102: the rest of normalize-under-binder (paths through a parameter's associated type, a where clause's only candidate, pointer impls' default methods, `()` closure patterns) (higher-ranked bounds, 60)](2026-12-01-27-region-check-102.md) |
| 2026-12-01 | [Region (lifetime) checking, part 103: impl where clauses on rigid projections, shared references as iterators, closure trait objects under binders, moves of associated types, where clauses of a struct on itself (higher-ranked bounds, 61)](2026-12-01-28-region-check-103.md) |
| 2026-12-01 | [Region (lifetime) checking, part 104: projections of bounds under binders as type arguments (E0309), trait objects under binders as their instances, impl where clauses under binders on GATs, fn where clauses by their bounds' type arguments, trait objects with the callee's lifetimes, impls for `()` as trait objects, where clauses naming `Self` (E0038) (higher-ranked bounds, 62)](2026-12-01-29-region-check-104.md) |
| 2026-12-01 | [Region (lifetime) checking, part 105: a function's placeholders in closures under binders (E0310), trait objects that elide lifetimes, object lifetime defaults of the callee's (higher-ranked bounds, 63)](2026-12-01-30-region-check-105.md) |
| 2026-12-01 | [Region (lifetime) checking, part 106: `ref mut` bindings of parameter patterns, bounds apart in lifetimes only (E0283) (higher-ranked bounds, 64)](2026-12-01-31-region-check-106.md) |
| 2026-12-01 | [Region (lifetime) checking, part 107: the clone of a reference to a reference, bounds proved by where clauses, opaque results under binders (higher-ranked bounds, 65)](2026-12-01-32-region-check-107.md) |
| 2026-12-02 | [Region (lifetime) checking, part 108: values through type parameters, returned holders of dropped locals, generic fns with std bounds (higher-ranked bounds, 66)](2026-12-02-01-region-check-108.md) |
| 2026-12-02 | [Region (lifetime) checking, part 109: borrows tied to their own places, impl outlives at prelude receivers, `Self` in closures (higher-ranked bounds, 67)](2026-12-02-02-region-check-109.md) |
| 2026-12-02 | [Region (lifetime) checking, part 110: type arguments only bounds name, struct bounds of parameter types (higher-ranked bounds, 68)](2026-12-02-03-region-check-110.md) |
| 2026-12-02 | [Region (lifetime) checking, part 111: associated type bounds, trait objects' bindings, late-bound method lifetimes (higher-ranked bounds, 69)](2026-12-02-04-region-check-111.md) |
| 2026-12-02 | [Region (lifetime) checking, part 112: implied bounds of projection results, early-bound lifetimes of fn items (higher-ranked bounds, 70)](2026-12-02-05-region-check-112.md) |
| 2026-12-02 | [Region (lifetime) checking, part 113: a closure that stores its parameter in a capture (higher-ranked bounds, 71)](2026-12-02-06-region-check-113.md) |
| 2026-12-04 | [NoCompiler: checking zustc's RV64 code for memory safety (spike)](2026-12-04-01-nocompiler-spike.md) |
| 2026-12-04 | [NoCompiler on AArch64: zustc's AArch64 code, and what a macOS port would need](2026-12-04-02-nocompiler-aarch64.md) |
| 2026-12-06 | [Survey notes: forge, and what zustc can take from it](2026-12-06-01-forge-survey.md) |
| 2026-12-06 | [Design notes: a store of per-crate outputs shared by projects (F)](2026-12-06-02-shared-store-design.md) |
| 2026-12-06 | [Design notes: a prepared interface of a dependency crate (rmeta)](2026-12-06-03-rmeta-design.md) |
| 2026-12-07 | [Region (lifetime) checking, part 114: lifetime errors of syntax, generic arguments and lints (higher-ranked bounds, 72)](2026-12-07-01-region-check-114.md) |
| 2026-12-07 | [Real-world benchmark apps: where zago is slow on application-shaped code](2026-12-07-02-realworld-bench.md) |
| 2026-12-07 | [Region (lifetime) checking, part 115: lifetime errors of async fns and async blocks (higher-ranked bounds, 73)](2026-12-07-03-region-check-115.md) |
| 2026-12-07 | [Region (lifetime) checking, part 116: calls of `impl Trait` results that capture no lifetime (regex-syntax)](2026-12-07-04-region-check-116.md) |
| 2026-12-07 | [Real-world apps under four build tools: zago, cargo, forge (and blaze)](2026-12-07-05-realworld-tools.md) |
| 2026-12-08 | [Region (lifetime) checking, part 117: precise capturing lists, the `impl Trait` capture lints, and calls of results that name an elided lifetime](2026-12-08-01-region-check-117.md) |
| 2026-12-08 | [Region (lifetime) checking, part 118: closures as the hidden type of `impl Fn` results, `use<..>` lists in every edition, and calls of results whose hidden type holds no reference](2026-12-08-02-region-check-118.md) |
| 2026-12-08 | [Region (lifetime) checking, part 119: values read through `&'static` fields of what a parameter points to, and placeholder checks of generic fns whose closures call methods of their bounds](2026-12-08-03-region-check-119.md) |
| 2026-12-08 | [Region (lifetime) checking, part 120: `&mut` places moved where the expected type is a type parameter, `for` loops over `&mut` places, and trait path calls whose types the path leaves open](2026-12-08-04-region-check-120.md) |
| 2026-12-08 | [Region (lifetime) checking, part 121: `&mut` places moved under inferred and holed `let` types, the first element of `vec![..]` and array literals, and reborrows held by generic results](2026-12-08-05-region-check-121.md) |
| 2026-12-09 | [Region (lifetime) checking, part 122: `&mut` places moved in the branches, block tails and `break` values of `let` initializers, `IntoIterator::into_iter(&mut w)`, and `VecDeque::iter_mut`](2026-12-09-01-region-check-122.md) |
| 2026-12-09 | [Region (lifetime) checking, part 123: labeled-block tails after a `break`, `format_args!` arguments held together, `break` values held until they are stored, and `VecDeque` iterator lengths](2026-12-09-02-region-check-123.md) |
| 2026-12-09 | [Region (lifetime) checking, part 124: values reborrowed through reference locals, format arguments that hold references, and `write!`'s destination](2026-12-09-03-region-check-124.md) |
| 2026-12-09 | [Region (lifetime) checking, part 125: reborrows through `&mut` locals, drains behind `&mut` references, str methods of Strings, and `write!` through `Deref`](2026-12-09-04-region-check-125.md) |
| 2026-12-09 | [Region (lifetime) checking, part 126: `write!` into boxed trait objects, moves among a two-phase borrow's arguments, and str methods the prelude left out](2026-12-09-05-region-check-126.md) |
| 2026-12-10 | [The development loop against cargo: every edit, on real crates and apps](2026-12-10-01-dev-loop-bench.md) |
| 2026-12-10 | [Region (lifetime) checking, part 127: compile-fail tests rejected at another line, error positions, and the false errors before them](2026-12-10-02-region-check-127.md) |
| 2026-12-10 | [Region (lifetime) checking, part 128: inference failures behind other errors, and tuple-struct constructors as field values](2026-12-10-03-region-check-128.md) |
| 2026-12-10 | [Region (lifetime) checking, part 129: false errors before the reported line, `?` operands with no output type, and projections of traits nothing implements](2026-12-10-04-region-check-129.md) |
| 2026-12-10 | [Region (lifetime) checking, part 130: `impl Trait` in a fn's bounds, variants through generic aliases, and destructuring `let`s without an initializer](2026-12-10-05-region-check-130.md) |
| 2026-12-10 | [Region (lifetime) checking, part 131: program types named like the prelude's, ranges as values, inferred array lengths, struct pattern fields, and float range patterns](2026-12-10-06-region-check-131.md) |
| 2026-12-11 | [Region (lifetime) checking, part 132: invalid left-hand sides of assignments, loops with an `else`, `self` and the crate root in use paths, `#![no_main]`, union field reads, and enum discriminants of a repr type](2026-12-11-01-region-check-132.md) |
| 2026-12-11 | [Region (lifetime) checking, part 133: drop check — `Drop` impls of what is not a local type, non-regular types' drop-check rules (E0320), casts of enums that implement `Drop`, and the `drop_bounds` / `dyn_drop` lints](2026-12-11-02-region-check-133.md) |
| 2026-12-11 | [Region (lifetime) checking, part 134: implied bounds — impl methods well formed under the trait's signature (E0491), cycles of implied clauses (E0391), `Self` in invariant places, and by-value arguments whose lifetimes the result does not name](2026-12-11-03-region-check-134.md) |
| 2026-12-11 | [Region (lifetime) checking, part 135: implied bounds — unnormalized projections in parameters imply their bounds (E0597, E0803), and closure bounds for one lifetime against higher-ranked ones (E0277)](2026-12-11-04-region-check-135.md) |
| 2026-12-12 | [Trait checking, part 136: coherence — impls overlap where another crate may add the impl a goal needs (E0119), and `Box<L>` against std trait bounds](2026-12-12-01-trait-check-136.md) |
| 2026-12-12 | [Trait checking, part 137: impl items whose lifetimes do not fit the trait's (E0308 method and const not compatible), and constants declared with `Self` (E0326)](2026-12-12-02-trait-check-137.md) |
| 2026-12-12 | [Trait checking, part 138: callable bounds on impls' associated types, the obligations of derives (E0277, E0369), and derives that conflict (E0119)](2026-12-12-03-trait-check-138.md) |
| 2026-12-12 | [Trait checking, part 139: trait items through a type's path, trait methods as values, and comparison methods of scalars](2026-12-12-04-trait-check-139.md) |
| 2026-12-12 | [Trait checking, part 140: impls for references beside the type's, default methods of impls for references, and integer literals through impls](2026-12-12-05-trait-check-140.md) |
| 2026-12-12 | [Trait checking, part 141: values coerced to trait objects, trait objects of the callee's type parameters, and defaults and const arguments of traits](2026-12-12-06-trait-check-141.md) |
| 2026-12-12 | [Trait checking, part 142: upcasts to supertraits with type arguments, supertraits named twice, upcasts that drop the principal trait, and `Any` as a supertrait](2026-12-12-07-trait-check-142.md) |
| 2026-12-12 | [Trait checking, part 143: std's comparison traits as supertraits with another right-hand side, and the arguments of supertraits at impls](2026-12-12-08-trait-check-143.md) |
| 2026-12-13 | [Trait checking, part 144: objects of std's comparison traits, items two traits give, primitives' comparison supertraits, and the signatures of operator impls](2026-12-13-01-trait-check-144.md) |
| 2026-12-13 | [Trait checking, part 145: std's marker traits, arrays in qualified paths, traits out of scope, and consts two traits give in any order](2026-12-13-02-trait-check-145.md) |
| 2026-12-13 | [Trait checking, part 146: copied and cloned of mutable references, String keys looked up by str, sums whose type nothing gives, and items through by_ref](2026-12-13-03-trait-check-146.md) |
| 2026-12-13 | [Trait checking, part 147: std's bounds of derived Debug, unwrap and Default, std traits through qualified paths, and ranges in derived comparisons](2026-12-13-04-trait-check-147.md) |
| 2026-12-13 | [Trait checking, part 148: comparison methods as values, methods no bound gives, and fn items against traits of fn pointers](2026-12-13-05-trait-check-148.md) |
| 2026-12-13 | [Trait checking, part 149: items no bound of std's gives, `?` through std's `From`, and `into` of type parameters](2026-12-13-06-trait-check-149.md) |
| 2026-12-14 | [Trait checking, part 150: unknown types in bounds' arguments, uncalled fns calling bound methods, and std's reflexive `From`](2026-12-14-01-trait-check-150.md) |
| 2026-12-14 | [Trait checking, part 151: relaxed bounds, unknown types in impl bounds, unused parameters with where clauses, and associated types as values](2026-12-14-02-trait-check-151.md) |
| 2026-12-14 | [Trait checking, part 152: generic argument counts of calls and annotations, and missing generics in bounds](2026-12-14-03-trait-check-152.md) |
| 2026-12-14 | [Trait checking, part 153: the program's trait bounds in generic bodies and constructors, and auto traits of closure bounds](2026-12-14-04-trait-check-153.md) |
| 2026-12-14 | [Trait checking, part 154: bounds with associated type bindings, std's Borrow impls, Debug impls' bounds and Default of references](2026-12-14-05-trait-check-154.md) |
| 2026-12-14 | [Trait checking, part 155: where clauses that name no parameter, unsized bindings, closure parameters and packed fields](2026-12-14-06-trait-check-155.md) |
| 2026-12-15 | [gpui apps: the first build and the edit loop, from 10 to 3000 views](2026-12-15-01-gpui-dev-loop.md) |
| 2026-12-17 | [Design notes: registry crates' derived data in the store](2026-12-17-01-registry-data-in-the-store.md) |
| 2026-12-20 | [T0 compatibility in zustc and zago](2026-12-20-03-t0-compatibility.md) |
