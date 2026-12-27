#!/usr/bin/env python3
"""Compare cold builds and edits of the real similarity-rs CLI, with no rustc fallback.

From the zust root on Linux, build release zago and run
    python3 bench/similarity_bench.py /path/to/mizchi/similarity --reps 3 --json /tmp/sim.json
The local checkout must contain REV and Cargo must already have its locked dependencies
(cargo fetch --locked at that revision). Only archived copies are built and edited.
Use an executable filesystem with about 2 GiB free for temporary files.

Wall time includes process startup and linking. The cold target and XDG cache start
empty for each tool in each round. Registry downloads and the OS page cache are warm.
The no-op number is the median of three commands. Each edit builds on the preceding
one. The second edit changes which duplicates are reported, and undo restores both.
"""

import argparse
import json
import os
from pathlib import Path
import re
from statistics import median
import subprocess
import tempfile
import time

REV = "8fa7879ac88e80f2c98c00e331f8ad19aa1a33bc"
PHASES = ("cold", "noop", "message", "threshold", "undo")
PROBE = """pub fn scale(records: &[i64]) -> i64 {
    let mut result = 0;
    for value in records {
        if *value > 0 {
            result += value * 2;
        } else {
            result -= 1;
        }
    }
    result
}
"""


def check_host_build(root, log):
    scripts = list((root / "build").glob("*/compiler"))
    workers = [line for line in log.splitlines() if "proc-macro worker " in line and " built by " in line]
    if (len(scripts) != 25 or any(not p.read_text().startswith("zustc ") for p in scripts)
            or len(workers) != 8 or len({line.split()[2] for line in workers}) != 8
            or any(" built by zustc" not in line for line in workers)
            or "falling back to rustc" in log):
        raise RuntimeError(f"unexpected host build ({len(scripts)} scripts, {len(workers)} workers)\n{log[-1500:]}")
    return {"build_scripts": len(scripts), "proc_macros": len(workers)}


def measure(work, archive, args, tool, expected):
    app = work / "app"
    app.mkdir()
    subprocess.run(["tar", "-xf", "-"], input=archive, cwd=app, check=True)
    (work / "dups.rs").write_text(PROBE + PROBE.replace("scale", "rebalance"))
    main = app / "crates/similarity-rs/src/main.rs"
    source = main.read_text()
    message = source.replace("Analyzing Rust", "Inspecting Rust", 1)
    threshold = message.replace("resolved.threshold,", "1.0,", 1)
    edits = {"message": message, "threshold": threshold, "undo": source}
    target = work / "target"
    env = os.environ.copy()
    for name in ("RUSTC_WRAPPER", "RUSTC_WORKSPACE_WRAPPER", "CARGO_BUILD_RUSTC_WRAPPER", "ZUST_STORE"):
        env.pop(name, None)
    env.update(CARGO_TARGET_DIR=str(target), XDG_CACHE_HOME=str(work / "cache"),
               RAYON_NUM_THREADS=str(args.jobs), CARGO_TERM_COLOR="never", NO_COLOR="1")
    if tool == "cargo":
        cmd = ["cargo", "build"]
        root = target / "debug"
    else:
        cmd = [str(args.zago.resolve()), "build", "--time", "--proc-macro-compiler", "zustc",
               "--build-script-compiler", "zustc"]
        root = target / "zust/debug"
    cmd += ["--offline", "--locked", "-p", "similarity-rs", "-j", str(args.jobs)]

    def build():
        start = time.monotonic_ns()
        result = subprocess.run(cmd, cwd=app, env=env, capture_output=True)
        elapsed = (time.monotonic_ns() - start) / 1e6
        log = (result.stdout + result.stderr).decode(errors="replace")
        if result.returncode:
            raise RuntimeError(f"{tool} build failed\n{log[-2500:]}")
        return elapsed, log

    row = {"tool": tool}
    for phase in PHASES:
        if phase in edits:
            main.write_text(edits[phase])
        if phase == "noop":
            samples = []
            for _ in range(3):
                ms, log = build()
                if ("Compiling " in log or re.search(r"\b[1-9]\d* fns compiled", log)
                        or " built by " in log or "falling back to rustc" in log):
                    raise RuntimeError(f"unexpected rebuild during {tool} no-op\n{log[-1500:]}")
                samples.append(ms)
            row["noop_samples"] = samples
            row[phase] = median(samples)
        else:
            row[phase], log = build()
            if phase == "cold" and tool == "zago":
                row.update(check_host_build(root, log))

        probe = subprocess.run([root / "similarity-rs", "-m", "3", "--fail-on-duplicates", "dups.rs"],
                               cwd=work, env=env, capture_output=True, timeout=30)
        banner = b"Inspecting Rust" if phase in ("message", "threshold") else b"Analyzing Rust"
        status = 0 if phase == "threshold" else 1
        if (probe.returncode != status or banner not in probe.stdout
                or (b"Duplicates in dups.rs" in probe.stdout) != bool(status)
                or probe.stdout != expected.setdefault("cold" if phase in ("noop", "undo") else phase, probe.stdout)):
            raise RuntimeError(f"{tool} returned unexpected output after {phase}: {probe!r}")
    return row


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("checkout", type=Path)
    parser.add_argument("--zago", type=Path, default=Path("target/release/zago"))
    parser.add_argument("--jobs", type=int, default=4)
    parser.add_argument("--reps", type=int, default=3)
    parser.add_argument("--json", type=Path)
    args = parser.parse_args()
    if args.reps < 1 or args.jobs < 1 or not args.zago.is_file():
        parser.error("provide a zago binary and positive --jobs and --reps")
    archive = subprocess.check_output(["git", "archive", REV], cwd=args.checkout)
    expected, rows = {}, []
    tools = ("cargo", "zago")
    print("milliseconds", *PHASES, flush=True)
    for n in range(args.reps):
        for tool in (tools if n % 2 == 0 else reversed(tools)):
            with tempfile.TemporaryDirectory() as tmp:
                row = measure(Path(tmp).resolve(), archive, args, tool, expected)
            rows.append(row)
            print(n + 1, tool, *(round(row[k], 2) for k in PHASES), flush=True)
    medians = {tool: {k: median(r[k] for r in rows if r["tool"] == tool) for k in PHASES} for tool in tools}
    for tool, metrics in medians.items():
        print("median", tool, *(round(metrics[k], 2) for k in PHASES))
    print("cargo/zago", *(f"{medians['cargo'][k] / medians['zago'][k]:.2f}x" for k in PHASES))
    if args.json:
        args.json.write_text(json.dumps({"revision": REV, "jobs": args.jobs, "unit": "ms",
                                         "runs": rows, "medians": medians}, indent=2) + "\n")


if __name__ == "__main__":
    main()
