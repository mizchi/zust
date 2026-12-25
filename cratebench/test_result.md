# cratebench: `zago test` と `cargo test`

`python3 cratebench/test.py --write` の結果 (lib・bin・tests/ のテスト。doc テストは数えない)。cargo の列は cargo での結果の数。

| クレート | 結果 | cargo: ok / FAILED / ignored | 詳細 |
|---|---|---:|---|
| adler2 | match | 6 / 0 / 0 | テスト 6 個 |
| cfg-if | match | 3 / 0 / 0 | テスト 3 個 |
| either | match | 8 / 0 / 0 | テスト 8 個 |
| fnv | match | 1 / 0 / 0 | テスト 1 個 |
| hex | zago-fails | 16 / 0 / 0 | error: crate `clap`: ~/.cargo/registry/src/index.crates.io-1949cf8c6b5b557f/clap-2.34.0/src/args/arg_builder/valued.rs:8:1: cannot find type `Fn (String) -> Result < () , String >` |
| itoa | match | 11 / 0 / 0 | テスト 11 個 |
| rustc-hash | match | 7 / 0 / 0 | テスト 7 個 |
