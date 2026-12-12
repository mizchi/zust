# rustix filesystem probe

This standalone Linux probe enables the `fs` feature of rustix 1.1.6, as used by tempfile. From this directory:

```sh
cargo check --locked
zago check -j 1
```

Use the `zago` and `zustc` binaries from the revision under test. Once checking succeeds, run `zago build` here and check the existing tempfile survey probe.
