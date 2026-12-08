#!/usr/bin/env python3
"""Measure stdio completion and diagnostic latency in proc-macro workspaces."""

import argparse
import os
from pathlib import Path
import statistics
import subprocess
import tempfile
import time

from lsp_compare import HERE, Lsp


def wait_for(ready, timeout, description):
    until = time.monotonic() + timeout
    while not ready():
        if time.monotonic() >= until:
            raise TimeoutError(description)
        time.sleep(0.01)


def completion(server, path, source, marker, candidate, timeout):
    off = source.index(marker) + len(marker)
    line = source.count("\n", 0, off)
    column = len(source[source.rfind("\n", 0, off) + 1 : off].encode("utf-16-le")) // 2
    started = time.monotonic()
    reply = server.request("textDocument/completion", {
        "textDocument": {"uri": path.as_uri()},
        "position": {"line": line, "character": column},
    }, timeout=timeout)
    elapsed = (time.monotonic() - started) * 1000
    if not reply or "error" in reply:
        raise RuntimeError(f"completion request failed: {reply}")
    items = (reply["result"] or {}).get("items", [])
    return elapsed, any(item["label"] == candidate for item in items)


def report(name, samples):
    durations = sorted(t for t, _ in samples)
    hits = sum(hit for _, hit in samples)
    p90 = durations[(len(durations) * 9 + 9) // 10 - 1]
    print(f"{name}: p50 {statistics.median(durations):.2f} ms, p90 {p90:.2f} ms, candidate {hits}/{len(samples)}", flush=True)


def gated_workspace(root):
    files = {
        "Cargo.toml": """[package]
name = "lsp-probe"
version = "0.0.0"
edition = "2024"

[dependencies]
delay = { path = "delay" }
""",
        "src/main.rs": """use delay::gated;
fn main() {
    let completion_target = 42;
    println!("{}", completion_target);
    gated!();
}
""",
        "delay/Cargo.toml": """[package]
name = "delay"
version = "0.0.0"
edition = "2024"

[lib]
proc-macro = true
""",
        "delay/src/lib.rs": """extern crate proc_macro;
use proc_macro::TokenStream;

#[proc_macro]
pub fn gated(_: TokenStream) -> TokenStream {
    std::fs::write("started", "").unwrap();
    let start = std::time::Instant::now();
    while std::fs::metadata("release").is_err() && start.elapsed().as_secs() < 60 {
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    TokenStream::new()
}
""",
    }
    for rel, text in files.items():
        path = root / rel
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(text)
    subprocess.run(["cargo", "generate-lockfile", "--offline"], cwd=root, check=True)


def measure(root, target, binary, reps, timeout):
    gated = target == "gated"
    path = root / "src/main.rs"
    source = path.read_text()
    points = {
        "gated": {"ordinary completion": ('println!("{}", compl', "completion_target")},
        "dioxus": {"rsx!": ("move |_| co", "count"), "#[component]": ("fn Ap", "App")},
        "leptos": {"view!": ('"Count: " {co', "count"), "#[component]": ("fn Ap", "App")},
    }[target]
    env = os.environ.copy()
    if gated:
        env["CARGO_TARGET_DIR"] = str(root / "target")
    stderr = tempfile.TemporaryFile(mode="w+t")
    server = Lsp([str(binary)], str(root), env=env, stderr=stderr)
    doc = {"uri": path.as_uri()}

    def sample(marker, candidate):
        return [
            completion(server, path, source, marker, candidate, timeout)
            for _ in range(reps)
        ]

    def sample_all(phase):
        for name, (marker, candidate) in points.items():
            report(f"{target} / {phase} / {name}", sample(marker, candidate))

    def diagnostic(version):
        return any(uri == doc["uri"] and v == version for _, uri, v in server.diags)

    try:
        init = server.request("initialize", {"rootUri": root.as_uri(), "capabilities": {}}, timeout=timeout)
        if not init or "result" not in init:
            raise RuntimeError(f"initialize failed: {init}")
        server.notify("initialized", {})
        server.notify("textDocument/didOpen", {"textDocument": {
            **doc, "version": 1, "languageId": "rust", "text": source,
        }})
        if gated:
            wait_for((root / "started").is_file, timeout, "the proc macro did not start")
            samples = sample(*points["ordinary completion"])
            report("gated / during expansion", samples)
            if diagnostic(1) or not all(hit for _, hit in samples):
                raise RuntimeError("expected completion to succeed while the macro was still blocked")
            (root / "release").touch()
        else:
            sample_all("after open")

        try:
            wait_for(lambda: diagnostic(1), timeout, "initial diagnostics")
        except TimeoutError:
            if gated:
                raise
            print(f"{target}: no version 1 diagnostics within {timeout:g} s", flush=True)

        started = time.time()
        # Add a valid, unrelated edit to the overlay.
        source += "\nfn lsp_probe_edit() {}\n"
        server.notify("textDocument/didChange", {"textDocument": {**doc, "version": 2},
                                               "contentChanges": [{"text": source}]})
        sample_all("after edit")
        try:
            wait_for(lambda: diagnostic(2), timeout, "edited diagnostics")
        except TimeoutError:
            if gated:
                raise
            print(f"{target}: no version 2 diagnostics within {timeout:g} s", flush=True)
        else:
            at = next(at for at, uri, v in server.diags if uri == doc["uri"] and v == 2)
            print(f"{target} / edit to diagnostics: {(at - started) * 1000:.2f} ms", flush=True)
    finally:
        if gated:
            (root / "release").touch()
        server.close()
        with stderr:
            stderr.seek(0)
            for line in stderr:
                if "the workspace's crates are not checked together" in line:
                    print(f"{target}: {line.strip()}", flush=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", type=Path, default=Path(HERE) / "target/release/zust-analyzer")
    parser.add_argument("--targets", nargs="+", choices=["gated", "dioxus", "leptos"], default=["gated", "dioxus", "leptos"])
    parser.add_argument("--reps", type=int, default=50)
    parser.add_argument("--timeout", type=float, default=30)
    args = parser.parse_args()
    if args.reps < 1 or args.timeout <= 0:
        parser.error("--reps and --timeout must be positive")
    for target in args.targets:
        if target == "gated":
            with tempfile.TemporaryDirectory(prefix="zust-lsp-macro-") as tmp:
                root = Path(tmp)
                gated_workspace(root)
                measure(root, target, args.binary.resolve(), args.reps, args.timeout)
        else:
            root = Path(HERE) / "cratebench/ui/apps" / target
            measure(root, target, args.binary.resolve(), args.reps, args.timeout)


if __name__ == "__main__":
    main()
