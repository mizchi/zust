# zago

A Cargo-compatible build driver for zustc (#28). It reads Cargo.toml and Cargo.lock, finds the sources (workspace
members, path dependencies, the crates.io packages that `cargo fetch` unpacked), activates features as cargo does,
and builds the graph with zustc's workspace build, in process.

Each profile keeps up to four workspace caches in `.zago-units/` by selected crates and resolved features. Switching back to a previous set
can reuse its objects and linked binaries after the normal input checks. A new set starts with hard links to
reusable crate files from the last successful build on filesystems that support them. The executable is still
published at `target/zust/<profile>/<name>`. A fifth configuration evicts the least recently modified cache.
`zago clean` removes them all.

| module | what |
|---|---|
| `toml`, `json` | a TOML parser and a JSON reader (no crates.io dependency) |
| `manifest` | Cargo.toml: targets, dependencies, features, workspace inheritance |
| `lock` | Cargo.lock, and where the locked sources are |
| `semver` | versions and requirements |
| `platform` | targets and `cfg(..)` platform keys |
| `resolve` | the package graph and feature activation |
| `build_script` | runs build scripts and reads their directives |
| `proc_macro_stub` | what stands in for a proc-macro crate |
| `compile` | the crate graph to zustc's workspace build |
| `metadata` | `zago metadata`: the JSON of `cargo metadata` |
| `test_runner` | `zago test`: one process per test, as nextest does |

Depends on: zustc. Tests: `tests/zago.rs` with `tests/fixtures`, and `cratebench/test.py` (real crates' tests
against `cargo test`).
