# zust-fuzz

Mutation-based fuzzing of zustc's front end and checker, and differential testing of generated programs against
rustc (`diff`, below). It uses std only (no libFuzzer, no nightly), so it runs anywhere cargo does, CI included.

```bash
cargo build --release -p zust-fuzz
target/release/zust-fuzz fuzz --target all --time 300            # 5 minutes over every target
target/release/zust-fuzz fuzz --target parse,expand-diff --time 60
target/release/zust-fuzz fuzz --target check --corpus out/rust-tests/tests/ui --time 600
target/release/zust-fuzz replay --target all out/fuzz/findings/panic-*.min.rs
target/release/zust-fuzz minimize --target parse --edition 2015 some_input.rs
```

## Targets

| target | what runs | a finding |
|---|---|---|
| `lex` | the parser's tokenizer, the item splitter, the lexer's token scan | a panic |
| `parse` | `parse::parse_file` | a panic |
| `expand` | the `macro_rules!` expander | a panic |
| `expand-diff` | the fast expander against the reference one (as `tests/macros_expand.rs` compares them) | a panic, or the two disagree |
| `prep` | the preprocessing: cfg, macros, module flattening, items moved out of bodies | a panic |
| `check` | `zustc check` in process: everything up to the type, borrow and region checks | a panic |

Every target also finds hangs (an input over `--timeout-ms`, 5 s by default) and crashes (a stack overflow or an
abort, which kill the worker process).

## How it works

- The corpus is the `.rs` files under `--corpus` (default: `examples/`, `tests/probe/`, `tests/fuzz/`), each up to
  64 KiB. Running over rustc's tests/ui (`python3 bench/rust_ui.py --fetch` puts it in `out/rust-tests/tests/ui`) gives
  the most varied inputs.
- A mutant applies 1 to 4 mutations on a rough token split: delete, duplicate or swap token ranges, insert or replace
  tokens from a dictionary of Rust's corner cases (delimiters, literal prefixes, comments, attributes, macro matchers,
  lifetimes, keywords), splice in a range of another file, or wrap a range in a delimiter pair (or half of one).
  The edition is picked per input.
- An input whose answer is new (the start of its first error, per target) joins the in-memory corpus, as a cheap
  stand-in for coverage feedback.
- The supervisor (`fuzz`) runs a worker process and restarts it after a crash or a hang. The worker writes each input
  to `<out>/current.rs` before it runs it, so the supervisor can save what killed it.
- A finding is saved under `<out>/findings/` (default `out/fuzz/findings/`) as `<kind>-<hash>.rs`, with
  `.min.rs` (minimized by delta debugging over tokens: the smallest source that fails at the same place) and `.txt`
  (where, the message, the edition). One place is reported once per worker.
- `--seed` makes a run reproducible. `fuzz` exits 1 when it found a panic, a hang or a crash. An `expand-diff`
  mismatch is saved and printed, and fails the run only with `--strict-diff`: random inputs are mostly invalid Rust,
  where the two expanders may tokenize differently without either being wrong.

## Differential testing against rustc (`diff`)

```bash
cargo build --release -p zust-fuzz -p zustc       # zust-fuzz and target/release/zustc
target/release/zust-fuzz diff --time 300              # 5 minutes on every core
target/release/zust-fuzz diff --time 60 --seed 7 --jobs 4 --out out/diff
```

Where the targets above look for panics in mostly invalid inputs, `diff` generates valid programs from a model
(`src/difftest.rs`), builds each with rustc and with zustc (`--zustc`, default `target/release/zustc`), runs both and
compares what they print. The model is method resolution, where zustc's bugs have been densest:

- one trait whose method is named like a builtin of str, slices, numbers or char (`len`, `abs`, `is_ascii`,
  `count_ones`, `sqrt`, `trim`, `to_string`, ..) or not, taking `self`, `&self` or `&mut self`, with or without a
  default
- impls of it for a struct, for the numbers, str, slices and arrays, for references to them, for references to a type
  parameter (`impl<T: [Tr +] [?Sized]> Tr for &T` / `&mut T`) and for every type (`impl<T> Tr for T`), and an inherent
  method of the name
- calls on receivers of several forms: `v`, `&v`, `&&v`, `&mut v`, `&&mut v`, `(*v)`, through a generic fn's bound
  (`g(v)`, `g(&v)`, `h(&v)`) and as path calls (`Tr::m(v)`, `Tr::m(&v)`, `Tr::m(&mut v)`). Each impl returns its own
  number, so the output tells which one ran.

A program rustc rejects (overlapping impls, an ambiguous call, a borrow of an immutable value) is repaired by leaving
out what its errors point at, and skipped when it cannot be. What zustc does with the rest:

| finding | what | saved in | fails the run |
|---|---|---|---|
| `wrong` | zustc's binary prints something else, or exits otherwise | `<out>/wrong/` | yes |
| `crash` | zustc's build panics, is killed, or hangs | `<out>/crash/` | yes |
| `reject` | zustc rejects a program rustc builds | `<out>/reject/`, once per first error message | no |

A finding is shrunk before it is saved, as property-based testing shrinks a counterexample: the calls, the impls,
the inherent method and the default are left out one at a time while rustc still builds it and zustc still gets it
wrong in the same way. The file holds the program, then the seed, the case number and both outputs in a comment.
Each case is generated from `--seed` and its number alone, so a run is reproducible.

After a fix, put the program in `tests/probe/` (it compares zustc with rustc there) with its expected output in
`tests/expected/`.

## After a fix

Put the minimized input in `tests/fuzz/` (with `// edition: N` on its first line if it needs one).
`tests/regressions.rs` runs every file there through every target and fails on a panic or a mismatch, and the
fuzzer starts from them.

CI: `.github/workflows/fuzz.yml` runs every target for a while each day (and on demand), and uploads the findings.
