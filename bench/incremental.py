#!/usr/bin/env python3
"""Incremental builds of two UI programs, with cargo and with zago: a GPUI app (gpui 0.3.0: a window with a view) and a
wasm-bindgen app (wasm-bindgen 0.2.130, for wasm32-unknown-unknown: exported functions and a type, imported ones).

usage: python3 bench/incremental.py [APP ...] [--reps N] [--json PATH] [--log PATH --commit SHA]
       (from the repository root, after `cargo build --release -p zago`; needs the network for `cargo fetch` the first
        time, and the wasm32-unknown-unknown target of rustup for the wasm-bindgen app)

Each cratebench/incremental/apps/<app>/ is such a program (Cargo.lock pins every crate). For each app and each tool, in
a work directory of its own (~/.cache/zust-incremental/<app>-<tool>, or $ZUST_INCREMENTAL_WORK):

  cold     a build with no target directory (seconds)
  no-op    the same build again
  edit     the build after a line is added at the start of `fn main` (`let _ = std::hint::black_box(N);`, another N
           each time): the median of --reps builds. The programs are not run: the GPUI one opens a window

cargo is `cargo build` (rustc's debug profile, incremental); zago is `zago build`, which builds the proc-macro crates
with rustc and the rest with zustc. A build that fails is reported with its first error and the crate it is in, and the
later scenarios of that tool are not timed: zago does not build either program yet.

--json writes the results; --log appends one row per app and tool to a TSV log (bench/incremental_log.tsv, which the
Incremental workflow keeps on main and the retrospective dashboard reads), with --commit as the commit measured.
"""
import argparse
import datetime as dt
import json
import os
import re
import shutil
import statistics
import subprocess
import sys
import time

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
APPS_DIR = os.path.join(ROOT, "cratebench/incremental/apps")
ZAGO = os.environ.get("ZAGO") or os.path.join(os.environ.get("CARGO_TARGET_DIR") or os.path.join(ROOT, "target"), "release/zago")
WORK = os.environ.get("ZUST_INCREMENTAL_WORK") or os.path.expanduser("~/.cache/zust-incremental")
# app -> the target it is built for (None: the host's)
APPS = {"gpui": None, "wasm-bindgen": "wasm32-unknown-unknown"}
TOOLS = ["cargo", "zago"]
# (a cold build of the GPUI app with cargo takes a minute or two on 4 cores; zago's may take longer before it stops)
TIMEOUT = 1800
LOG_COLUMNS = ["time", "commit", "app", "tool", "status", "cold_s", "noop_s", "edit_s", "crates", "failed_crate", "error"]


def clean_env():
    env = dict(os.environ)
    for k in list(env):
        if k.startswith(("ZUSTC_", "CARGO_BUILD_", "RUSTFLAGS", "CARGO_ENCODED_RUSTFLAGS")):
            del env[k]
    env["CARGO_TERM_COLOR"] = "never"
    return env


def build_cmd(tool, target):
    cmd = ["cargo", "build"] if tool == "cargo" else [ZAGO, "build"]
    cmd.append("--offline")
    if target:
        cmd += ["--target", target]
    return cmd


def run(cmd, cwd, timeout=TIMEOUT):
    """(seconds, exit code (None on a timeout), output)"""
    t0 = time.monotonic()
    try:
        p = subprocess.run(cmd, cwd=cwd, capture_output=True, text=True, env=clean_env(), timeout=timeout)
        return time.monotonic() - t0, p.returncode, p.stdout + p.stderr
    except subprocess.TimeoutExpired as e:
        out = (e.stdout or b"").decode(errors="replace") + (e.stderr or b"").decode(errors="replace")
        return time.monotonic() - t0, None, out


def first_error(out):
    """The first error of a failed build, without the registry's path, and the crate it is in"""
    errors = [l.strip() for l in out.splitlines() if l.lstrip().startswith("error")]
    line = errors[0] if errors else ""
    # (`error: rustc could not compile `x v1.0`:` is followed by rustc's own first error)
    if line.endswith(":") and len(errors) > 1:
        line += " " + errors[1]
    line = re.sub(r"/\S*/registry/src/[^/]+/", "", line)
    m = re.search(r"could not compile `([\w-]+)", line) or re.search(r"crate `([\w-]+)`", line)
    return line[:300], m.group(1) if m else None


def prepare(app, tool):
    """The app's work directory for a tool: its files as checked in (a target directory there is kept)"""
    src = os.path.join(APPS_DIR, app)
    d = os.path.join(WORK, f"{app}-{tool}")
    os.makedirs(d, exist_ok=True)
    shutil.rmtree(os.path.join(d, "src"), ignore_errors=True)
    shutil.copytree(os.path.join(src, "src"), os.path.join(d, "src"))
    for f in ("Cargo.toml", "Cargo.lock"):
        shutil.copy(os.path.join(src, f), os.path.join(d, f))
    subprocess.run(["cargo", "fetch", "--locked"], cwd=d, check=True, env=clean_env())
    return d


class Edit:
    """The edit-app edit: a line at the start of `fn main`, and the file as it was"""
    def __init__(self, d):
        self.path = os.path.join(d, "src/main.rs")
        self.text = open(self.path).read()
        self.at = re.search(r"^fn main\(\)[^{]*\{\n", self.text, re.M).end()

    def apply(self, n):
        open(self.path, "w").write(self.text[:self.at] + f"    let _ = std::hint::black_box({n}u32);\n" + self.text[self.at:])
        # (a file's mtime may be the one of the build before on a coarse clock)
        time.sleep(0.02)

    def revert(self):
        open(self.path, "w").write(self.text)
        time.sleep(0.02)


def measure(app, tool, reps):
    target = APPS[app]
    d = prepare(app, tool)
    cmd = build_cmd(tool, target)
    r = dict(app=app, tool=tool, target=target or "host", status="pass", cold_s=None, noop_s=None, edit_s=None,
             crates=None, failed_crate=None, error=None)
    shutil.rmtree(os.path.join(d, "target"), ignore_errors=True)

    def step(name, seconds, code, out):
        if code == 0:
            return True
        r["status"] = "timeout" if code is None else "fail"
        r["error"], r["failed_crate"] = first_error(out) if code is not None else (f"{name}: no result in {TIMEOUT} s", None)
        print(f"  {app} {tool} {name}: {r['status']} {r['error']}", file=sys.stderr)
        return False

    s, code, out = run(cmd, d)
    if tool == "cargo":
        r["crates"] = len({m.group(1) for m in re.finditer(r"^\s*Compiling (\S+ v\S+)", out, re.M)})
    if not step("cold", s, code, out):
        return r
    r["cold_s"] = round(s, 3)
    s, code, out = run(cmd, d)
    if not step("no-op", s, code, out):
        return r
    r["noop_s"] = round(s, 3)
    e = Edit(d)
    times = []
    try:
        for i in range(reps):
            e.apply(int(time.time()) % 100000 + i)
            s, code, out = run(cmd, d)
            if not step("edit", s, code, out):
                return r
            times.append(s)
    finally:
        e.revert()
        run(cmd, d)
    r["edit_s"] = round(statistics.median(times), 3)
    print(f"  {app} {tool}: cold {r['cold_s']} s, no-op {r['noop_s']} s, edit {r['edit_s']} s", file=sys.stderr)
    return r


def append_log(path, rows, commit, when):
    new = not os.path.exists(path) or os.path.getsize(path) == 0
    with open(path, "a") as f:
        if new:
            f.write("\t".join(LOG_COLUMNS) + "\n")
        for r in rows:
            v = dict(r, time=when, commit=commit)
            f.write("\t".join("" if v.get(c) is None else str(v[c]).replace("\t", " ").replace("\n", " ") for c in LOG_COLUMNS) + "\n")


def main():
    ap = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    ap.add_argument("apps", nargs="*", default=list(APPS))
    ap.add_argument("--reps", type=int, default=3)
    ap.add_argument("--tools", default=",".join(TOOLS))
    ap.add_argument("--json")
    ap.add_argument("--log")
    ap.add_argument("--commit", default="")
    a = ap.parse_args()
    unknown = [x for x in a.apps if x not in APPS]
    if unknown:
        sys.exit(f"unknown app: {', '.join(unknown)} (known: {', '.join(APPS)})")
    tools = [t for t in a.tools.split(",") if t]
    if "zago" in tools and not os.path.exists(ZAGO):
        sys.exit(f"no zago at {ZAGO}: cargo build --release -p zago")
    when = dt.datetime.now(dt.timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ")
    rows = []
    for app in a.apps:
        for tool in tools:
            rows.append(measure(app, tool, a.reps))
    print(f"{'app':<14}{'tool':<7}{'status':<9}{'cold s':>8}{'no-op s':>9}{'edit s':>8}  error")
    for r in rows:
        f = lambda v: "—" if v is None else f"{v:.2f}"
        print(f"{r['app']:<14}{r['tool']:<7}{r['status']:<9}{f(r['cold_s']):>8}{f(r['noop_s']):>9}{f(r['edit_s']):>8}  {r['error'] or ''}")
    if a.json:
        with open(a.json, "w") as f:
            json.dump(dict(time=when, commit=a.commit, results=rows), f, indent=1)
    if a.log:
        append_log(a.log, rows, a.commit, when)


if __name__ == "__main__":
    main()
