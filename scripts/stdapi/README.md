# std API coverage

The data behind the "std API coverage against rustc 1.100.1" section of
<https://mizchi.github.io/zust/dashboard/#std>: which public items of std zustc accepts.

Every item of std that is stable in rustc 1.100.1 (types, traits, functions, constants, inherent methods,
associated constants, enum variants, trait methods and trait impls) gets a probe: a small fn that uses it. rustc
1.100.1 decides which form of a probe is valid, and `zustc check` is asked about that one. An item is missing when
its probe does not pass.

| file | stage | writes (under `out/stdapi/`) |
|---|---|---|
| `api.py` | 1 | (imported by `probes.py`) core, alloc and std from rust-docs-json, and the public path of each item under `std::` |
| `probes.py` | 2 | `probes.pkl`: one probe per item, with up to a few variants |
| `oracle.py` | 3 | `oracle.pkl`: the first variant of each probe that rustc 1.100.1 accepts |
| `check.py` | 4 | `zust.pkl`: `zustc check` on each valid probe, one probe to a file |
| `site_data.py` | 5 | `site/dashboard/stdapi.json`, the page's data (one row per item, with zustc's first error and the probe) |
| `recheck.py` | 4 + 5 | `site/dashboard/stdapi.json` again, from the probes it already holds (no rustc toolchains needed) |
| `common.py` | | the toolchains, the paths and the compiler runners |

## Running it

```bash
rustup toolchain install 1.100.1 nightly-2026-11-24
rustup component add rust-docs-json --toolchain nightly-2026-11-24
cargo build --release --bin zustc
python3 scripts/stdapi/probes.py      # about 15 s
python3 scripts/stdapi/oracle.py      # rustc on about 19,000 variants, 300 to a file; a few seconds
python3 scripts/stdapi/check.py       # zustc check on about 13,000 files; under a minute on 4 cores
python3 scripts/stdapi/site_data.py
```

`JOBS` sets the number of compiler processes (4), `ZUSTC` another zustc, `STDAPI_WORK` another work directory. The
rustc stages need to run again only when the toolchains or the probes change; after a change to zustc, rerun
`check.py` and `site_data.py`. Without the toolchains (or the work directory of an earlier run), `recheck.py` does the
same from the JSON: each row keeps the probe rustc accepted, and only zustc's answer is asked again (`--dry` prints
the counts and the rows that changed without writing).

```bash
cargo build --release --bin zustc
python3 scripts/stdapi/recheck.py
```

## What the numbers mean, and what they leave out

- A probe is non-generic: type parameters are replaced by concrete types chosen from their bounds (an `Iterator` is a
  `std::vec::IntoIter<i32>`, a `Pattern` is a `char`, a closure argument is a closure). zustc does not check the body
  of a generic fn that is never called, so a generic probe would pass whatever it used.
- Trait methods use qualified calls such as `<Vec<u8> as std::io::Write>::write(recv, buf)`. This tests the named
  trait even when another method has the same name. The probe also requires zustc to accept that call syntax.
- A trait impl is probed as a bound, `fn n<X: Trait<A>>() {}` called with the type. That figure is an upper bound:
  zustc does not check some of a bound's trait arguments, so `String: From<u128>` and `i32: Add<String>` pass.
- zust's prelude takes from std what the names in a file need, so each probe is checked alone in its file.
- A few items fail only when their type is named. zust's `Peekable` has one more type parameter than std's, so a
  probe that writes `Peekable<I>` fails while `.peekable()` works; `DebugList` is the same.
- Only the front end is tested (`zustc check`), not code generation or running.
- Not covered: macros, OS modules other than `unix` / `linux` / `fd` / `raw` / `net`, `arch`, `intrinsics`, `simd`,
  `f16` / `f128`, unstable items, and items without a probe rustc accepts (the `unverified` count in the JSON).
