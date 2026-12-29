"""Shared runner for offline builds of pinned applications with strict host tools."""

import argparse
import json
import os
from pathlib import Path
import re
from statistics import median
import subprocess
import tempfile
import time

def check_host_build(root, log, scripts_expected, workers_expected, distinct):
    scripts = list((root / "build").glob("*/compiler"))
    workers = [line for line in log.splitlines() if "proc-macro worker " in line and " built by " in line]
    if (len(scripts) != scripts_expected or any(not p.read_text().startswith("zustc ") for p in scripts)
            or len(workers) != workers_expected or len({line.split()[2] for line in workers}) != distinct
            or any(" built by zustc" not in line for line in workers)
            or "falling back to rustc" in log):
        raise RuntimeError(f"unexpected host build ({len(scripts)} scripts, {len(workers)} workers)\n{log[-1500:]}")
    return {"build_scripts": len(scripts), "proc_macros": len(workers)}


def measure(work, args, tool, expected, prepare, probe, hosts, *, release=False, settle=False):
    app = work / "app"
    app.mkdir()
    main, edits, flags = prepare(app, work)
    phases = ("cold", "noop", *edits)
    profile = "release" if release else "debug"
    target = work / "target"
    env = os.environ.copy()
    for name in ("RUSTC_WRAPPER", "RUSTC_WORKSPACE_WRAPPER", "CARGO_BUILD_RUSTC_WRAPPER", "ZUST_STORE",
                 "RUSTFLAGS", "CARGO_ENCODED_RUSTFLAGS"):
        env.pop(name, None)
    env.update(CARGO_TARGET_DIR=str(target), XDG_CACHE_HOME=str(work / "cache"),
               RAYON_NUM_THREADS=str(args.jobs), CARGO_TERM_COLOR="never", NO_COLOR="1")
    if tool == "cargo":
        cmd = ["cargo", "build"]
        root = target / profile
    else:
        cmd = [str(args.zago.resolve()), "build", "--time", "--proc-macro-compiler", "zustc",
               "--build-script-compiler", "zustc"]
        root = target / "zust" / profile
    cmd += ["--offline", "--locked", *flags, "-j", str(args.jobs)]
    if release:
        cmd.append("--release")

    def build():
        start = time.monotonic_ns()
        result = subprocess.run(cmd, cwd=app, env=env, capture_output=True)
        elapsed = (time.monotonic_ns() - start) / 1e6
        log = (result.stdout + result.stderr).decode(errors="replace")
        if result.returncode:
            raise RuntimeError(f"{tool} build failed\n{log[-2500:]}")
        if "falling back to rustc" in log:
            raise RuntimeError(f"unexpected rustc fallback\n{log[-1500:]}")
        return elapsed, log

    def rebuilt(log):
        return bool("Compiling " in log or re.search(r"\b[1-9]\d* fns compiled", log) or " built by " in log)

    row = {"tool": tool}
    for phase in phases:
        if phase in edits:
            main.write_text(edits[phase])
        if phase == "noop":
            if settle:
                # Some build scripts watch the whole package, including outputs
                # from the first build. Record that invocation for both tools.
                row["post_cold"], log = build()
                row["post_cold_rebuilt"] = rebuilt(log)
            samples = []
            for _ in range(3):
                ms, log = build()
                if rebuilt(log):
                    raise RuntimeError(f"unexpected rebuild during {tool} no-op\n{log[-1500:]}")
                samples.append(ms)
            row["noop_samples"] = samples
            row[phase] = median(samples)
        else:
            row[phase], log = build()
            if phase == "cold" and tool == "zago":
                row.update(check_host_build(root, log, *hosts))
        probe(root, work, env, tool, phase, expected)
    return row


def arguments(description, checkout=False):
    parser = argparse.ArgumentParser(description=description, formatter_class=argparse.RawDescriptionHelpFormatter)
    if checkout:
        parser.add_argument("checkout", type=Path)
    parser.add_argument("--zago", type=Path, default=Path("target/release/zago"))
    parser.add_argument("--jobs", type=int, default=4)
    parser.add_argument("--reps", type=int, default=3)
    parser.add_argument("--json", type=Path)
    args = parser.parse_args()
    if args.reps < 1 or args.jobs < 1 or not args.zago.is_file():
        parser.error("provide a zago binary and positive --jobs and --reps")
    return args


def speedup(ratio):
    if ratio == 1:
        return "1x"
    for digits in (2, 4):
        value = f"{ratio:.{digits}f}"
        if float(value) != 1:
            return value + "x"
    return "<1x" if ratio < 1 else ">1x"


def compare(args, revision, phases, prepare, probe, hosts, **options):
    expected, rows = {}, []
    tools = ("cargo", "zago")
    print("milliseconds", *phases, flush=True)
    for n in range(args.reps):
        for tool in (tools if n % 2 == 0 else reversed(tools)):
            with tempfile.TemporaryDirectory() as tmp:
                row = measure(Path(tmp).resolve(), args, tool, expected, prepare, probe, hosts, **options)
            rows.append(row)
            print(n + 1, tool, *(round(row[k], 2) for k in phases), flush=True)
    medians = {tool: {k: median(r[k] for r in rows if r["tool"] == tool) for k in phases} for tool in tools}
    for tool, metrics in medians.items():
        print("median", tool, *(round(metrics[k], 2) for k in phases))
    print("cargo/zago", *(speedup(medians["cargo"][k] / medians["zago"][k]) for k in phases))
    if args.json:
        args.json.write_text(json.dumps({"revision": revision, "jobs": args.jobs, "unit": "ms",
                                         "runs": rows, "medians": medians}, indent=2) + "\n")
