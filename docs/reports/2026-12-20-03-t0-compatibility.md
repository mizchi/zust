# T0 compatibility in zustc and zago

Date: 2026-12-20

Of 45 open T0 issues examined, 42 had their reported examples working after the
rebase onto 00c757a4f4 and the fixes in [#2319](https://github.com/mizchi/zust/pull/2319).
This includes fixes already on main. Three more passed their reduced examples but
still failed to build the application.

## Checking the fixes

I compared the output of 82 new programs in tests/acg with rustc and checked the
expected output files against those runs. They exercise trait selection, inferred
type arguments, closures, module paths, collection and string methods, formatting
and other library operations. The workspace and zago tests also exercise features
and aliases across crate boundaries, doc tests, and missing and stale lockfiles.

Both serde examples from #1342 printed the expected nested variants. The derive
application now uses an internal `op` tag again. The JSON for its commands changed
from 318 to 330 bytes, and the new checksum from the Cargo build is
`540ccffc89d79a01`. The zago build produced the same output.

The first UI comparison exposed a regression in the size of the discriminant in
a C enum with payloads. After the fix, the UI comparison reported zero baseline
regressions and 51 new passes. Inspection of the compile-fail diagnostics excluded
two that failed for a different reason. The baseline gained 26 run-pass, 10
check-pass and 13 compile-fail cases.

## Compilation costs

The extra formatting code initially exceeded the cache size budgets. Following
references to prelude formatting implementations and encoding common relocation
names compactly allowed the original budgets to stand.

In a local build of the derive application, adding a line to main recompiled
3,234 functions. The first incremental build omits unused dependency bodies,
changing the set of aliases and associated types used in cache keys. Keeping all
the bodies cut the count to 20 but made later edits process larger inputs.
The implementation keeps dependency pruning and the existing invalidation rules.
It reuses Cranelift code when two instantiations have equal function stencils,
binding relocations for each caller. A test calls different symbols through
otherwise identical functions.

## Remaining failures

- #2281 reaches `Default::default` used as a value in ratatui-core.
- #2282 reaches an unresolved type parameter in image's sampling code.
- #2302 reaches the selection of a BodyExt method in reqwest.

The two reported expressions in der also got past their original errors.
A check of the full p256 graph still found nine other errors across five crates.
The doc test collector works line by line, and scoped thread borrowing remains
conservative.
