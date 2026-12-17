# gpui apps

`Cargo.lock` pins the graph of a gpui application on Linux: `gpui = "=0.3.0"` and
`gpui_platform = { version = "=0.3.0", features = ["x11", "wayland"] }` (640 packages in the lock, every platform's;
cargo builds 443 of them for x86-64 Linux). `bench/gpui_gen.py` writes apps of N views next to a copy of it, and
`bench/gpui_bench.py` times their edit loop with cargo and zago
([the report](../../docs/reports/2026-12-15-01-gpui-dev-loop.md)).

- gpui tracks the latest stable Rust: 0.3.0 needs rustc 1.98 or later (gpui-macros uses `str::trim_prefix`).
- `gpui_platform`'s Linux backends are features, off by default; without them `application()` runs the headless
  platform and opens no window.
- The build scripts probe X11 and Wayland with pkg-config: `libxkbcommon-x11-dev`, `libwayland-dev`, `libxcb1-dev`,
  `libfontconfig1-dev`, `libfreetype-dev`. To run an app without a display: `xvfb-run -a target/debug/gpui-app` (wgpu
  draws with Mesa's software GL; `BENCH_QUIT=1` quits after the first frame).
