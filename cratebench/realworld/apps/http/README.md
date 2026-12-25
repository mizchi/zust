# Loopback application comparison

Run these commands at the repository root on x86-64 Linux with Rust and the rust-src component installed.

```sh
cargo build --locked --release -p zustc -p zago
cargo fetch --locked --manifest-path cratebench/realworld/apps/http/Cargo.toml
python3 bench/http_app.py
```

The comparison builds a temporary copy with Cargo and zago in frozen mode. The client calls a service on an ephemeral loopback port. The test checks JSON fields, stdout, stderr and exit codes. It also sends invalid JSON, omits a required CLI argument and cancels a pending request. A subsequent successful request and a graceful shutdown check that the service remains usable.

The second build changes the shared serde field name. The third changes the handler greeting. Each edit runs with the previous build directory and again with a fresh target directory. A mismatch prints a unified diff with the tool, edit and build mode. Re-run the same command to replay the sequence. Use `--cargo-only` to check the reference behavior or `--zago PATH` to select another zago binary.
