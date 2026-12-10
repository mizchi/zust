# The development loop against cargo: every edit, on real crates and apps

Date: 2026-12-10

zust's aim is to be ahead of rustc in development builds on most paths. The benches measured only part of the edit
loop, so this adds the rest of it and puts every path under a floor in the weekly `rustc ratio` workflow.

In short: **zust is ahead on 45 of 100 paths**. It is ahead everywhere on generated code, base64, and every no-op
build. It is behind on most edits of syn and of the larger apps, and on `zago check` everywhere but base64.

## What is measured

`bench/scenarios.py` uses four libraries as path dependencies of a small app: base64, hashbrown, rand and syn.
`bench/realworld.py` uses four apps that depend on crates.io: errors, derive, async and service. Each edit is built by
zago and by cargo, one after the other, on the same machine.

| scenario | the edit, then the build | new |
|---|---|---|
| cold, no-op | (no edit) | |
| body, generic | a line in the body of a plain function, or of a generic one | |
| add-fn, comment | a new public function, or a comment | |
| sig | a parameter added to a function and to its calls | yes |
| field | a field added to a struct and to where it is built | yes |
| app (edit-app) | a line in the app's `main` | |
| edit-type | a doc comment on a type with derives (realworld) | |
| error | a type error (`let _: u32 = "..."`): the build fails | yes |
| fix | the error taken out again: the build that follows | yes |
| check | `zago check` against `cargo check`, after an edit of a function's body | yes |
| test | `zago test` against `cargo test`, after an edit of a function's body | yes |
| revert | the files back as they were | |

`bench/rustc_ratio.py` gives every scenario a floor in `bench/rustc_ratio.txt`. That includes the realworld apps
(`rw <app> <scenario>`). It also prints the number of paths on which zust is ahead.

The workflow had never passed: it checked out the repository without the `cratebench/vendor` submodules, which
`bench/deps_bench.py` builds. It now checks them out.

## Results

The setup:

- A 4-core container (Intel Xeon @ 2.30 GHz) on main `65cf5bf`, with rustc 1.100.1.
- Each time is the median of 3.
- Each ratio is cargo's time over zago's: above 1, zust is ahead.

```
python3 bench/rustc_ratio.py measure --reps 3
```

### Libraries as path dependencies

| cargo / zago | cold | no-op | body | generic | add-fn | comment | sig | field | app | error | fix | check | test |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| base64 (8k lines) | 3.4x | 1.8x | 2.5x | 2.8x | 2.8x | 2.8x | 2.7x | 3.1x | 1.9x | 2.0x | 5.0x | 1.6x | 2.3x |
| hashbrown (23k) | 1.4x | 1.9x | 1.1x | 1.3x | 1.2x | **0.96x** | 1.5x | 1.5x | **0.70x** | **0.91x** | 2.9x | **0.30x** | 1.1x |
| rand (10k) | **0.89x** | 2.2x | **0.87x** | **0.96x** | **0.91x** | **0.95x** | **0.99x** | **0.86x** | **0.50x** | **0.42x** | 2.1x | **0.13x** | **0.86x** |
| syn (50k) | **0.89x** | 2.7x | **0.43x** | **0.45x** | **0.50x** | **0.49x** | **0.50x** | **0.58x** | **0.44x** | **0.21x** | **0.62x** | **0.20x** | **0.56x** |

The no-op ratios use 10 ms for zago's time, which is 4-12 ms. The rustc-ratio floors do the same (`MIN_MS`).

### Apps on crates.io

Times in milliseconds (cold in seconds), zago / cargo:

| | cold | no-op | edit-app | edit-type | field | error | fix | check | test |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| errors (4 crates) | 4.5 / 3.8 s | 9 / 21 | **103 / 229** | **177 / 250** | **148 / 291** | **81 / 97** | **12 / 165** | 125 / 89 | 187 / 142 |
| derive (serde) | 9.4 / 5.9 s | 9 / 34 | 1106 / 567 | 1498 / 1090 | 1568 / 877 | 792 / 181 | **37 / 288** | 5040 / 195 | 1106 / 304 |
| async (tokio) | 14.2 / 5.2 s | 10 / 26 | 2191 / 194 | 2129 / 436 | 2083 / 448 | 1863 / 77 | 272 / 167 | 7481 / 73 | 2282 / 140 |
| service (26 crates) | 32.4 / 7.8 s | 15 / 36 | 5391 / 320 | 4999 / 518 | 4590 / 761 | 3835 / 115 | 363 / 285 | 15903 / 119 | 4648 / 257 |

Bold: zago is faster.

### Generated code

zust stays far ahead on generated code. On gen1000 (rustc / zustc):

| cold | no-op | edit |
|---:|---:|---:|
| 4.1x | 23x | 9.5x |

On `bench/deps_bench.py` (56 crates, cargo / zust):

| cold | no-op | low-body | low-sig | app-body |
|---:|---:|---:|---:|---:|
| 2.2x | 5.2x | 14x | 8.9x | 2.1x |

## What the numbers say

1. **`zago check` is the weakest path.** zago's check after a body edit is slower than its own edit build in every
   project but base64. On derive, async and service it is 26-134x slower than `cargo check` (service: 15.9 s against
   0.12 s). `check_workspace` caches only in memory, inside one `Session` (as zust-analyzer keeps it), so each
   `zago check` checks every crate's functions again, the dependencies included. An on-disk cache like the build's
   would bring it below the edit build.
2. **A build that fails is slow.** In the `error` scenario cargo stops at the crate with the error. zago's failing
   build takes nearly as long as an edit build (service: 3.8 s against 5.4 s): 0.03-0.23x cargo's speed on derive,
   async and service, and 0.21x on syn.
3. **`fix` is fast because zust caches by content.** When an error is taken out, the files are again as they were at
   the last good build. zago finds every function in its cache (12-363 ms); cargo builds the crate again. This is
   real (an edit is often undone), but it says little about an edit that is new.
4. **Edits of a large library or app remain behind.**
   - syn: 0.4-0.6x.
   - async and service: an edit of `main` takes 2-5 s against cargo's 0.2-0.3 s.
   - rand, hashbrown's `app`: below 1 as well, as the previous measurement found (re-reading each dependency's
     interface, `interface_hash`).

## Next

- An on-disk cache for `zago check` (item 1).
- Type errors reported before the work only a successful build needs (item 2).
- The large-app edit path, already the subject of [the rmeta plan](2026-12-06-03-rmeta-design.md).

The floors in `bench/rustc_ratio.txt` were set on a local machine. The runner's `env` differs from it, so the first
run of the workflow sets every floor anew, the new paths included.
