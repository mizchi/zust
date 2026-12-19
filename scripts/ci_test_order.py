#!/usr/bin/env python3
"""The tests CI runs first, before the whole half: those likely to fail.

  python3 scripts/ci_test_order.py first --list LIST --base REV [--prev FILE ..] [--threads N] --out FILTER
  python3 scripts/ci_test_order.py record [--list LIST] [--prev FILE ..] --log LOG [--log LOG ..] --out FILE

`first` writes a nextest filter (`-E`) of the tests of LIST that are likely to fail, or no file when there are none:
  - the tests that failed in the last run of this pull request (the FILEs that `record` wrote), the long ones too (at
    most N of those: one wave of the test threads)
  - the tests that the change edits: a test fn, in a test file or a crate's src/, with a changed line in it (the diff
    from REV), but not a long test (one that .config/nextest.toml starts first: those start first anyway)
LIST is `cargo nextest list --message-format oneline` of this half (`--partition slice:K/2`, with no filter: nextest
slices a filtered list again, so the tests chosen here are taken from the half's own list).

The tests chosen run once more in the half's whole run: the first run only shows a failure early (its own step), the
whole run decides, as it did before. Nothing here leaves a test out of it.

`record` writes the tests that failed: the failures in the LOGs (nextest's output), and those of the FILEs that the LOGs
did not run again (a run cancelled midway keeps what it did not get to) and that are still in this half's LIST (a test
that moved to the other half is the other half's to run first: its `first` reads both halves' FILEs).
"""

import argparse
import json
import os
import re
import subprocess
import sys
import tomllib

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
ANSI = re.compile(r"\x1b\[[0-9;]*[A-Za-z]")
# (nextest's line for a test that ended: `PASS [   1.234s] (  12/1058) zustc::check name`; the count is not in every
# version)
RESULT = re.compile(r"^\s*([A-Z][A-Z-]*(?: \d+/\d+)?)\s+\[[^\]]*\]\s+(?:\([^)]*\)\s+)?(\S+)\s+(\S+)\s*$")
PASSED = {"PASS", "LEAK"}
# (and not a failure: SIGINT and SIGTERM are what a cancelled run sends its tests)
NOT_AN_END = {"SLOW", "START", "RETRY", "SETUP", "TRY", "CANCEL", "SIGINT", "SIGTERM", "SIGHUP"}
FN = re.compile(r'^\s*(?:pub(?:\([^)]*\))?\s+)?(?:const\s+)?(?:async\s+)?(?:unsafe\s+)?(?:extern\s+"[^"]*"\s+)?'
                r"fn\s+([A-Za-z_]\w*)")
HUNK = re.compile(r"^@@ -\d+(?:,\d+)? \+(\d+)(?:,(\d+))? @@")
# (a filter is one argument: Linux takes at most 128 KiB in one)
MOST = 1000


def read_tests(path):
    """[(binary id, test name)] of a list file, in its order (nextest colors it where CARGO_TERM_COLOR=always,
    as in CI)"""
    with open(path) as f:
        pairs = [ANSI.sub("", line).split() for line in f]
    return [(p[0], p[1]) for p in pairs if len(p) == 2]


def read_failed(paths):
    failed = set()
    for p in paths:
        if os.path.exists(p):
            failed.update(read_tests(p))
    return failed


def results(path):
    """{(binary id, test name): passed} of one nextest output, the last result of each test"""
    out = {}
    with open(path, errors="replace") as f:
        lines = f.read().splitlines()
    for line in lines:
        m = RESULT.match(ANSI.sub("", line))
        if not m:
            continue
        status = m.group(1).split()[0]
        if status in NOT_AN_END:
            continue
        out[(m.group(2), m.group(3))] = status in PASSED or status == "FLAKY"
    return out


def long_tests(config):
    """(exact names, patterns) of the tests that .config/nextest.toml gives a priority: the longest ones"""
    exact, patterns = set(), []
    with open(config, "rb") as f:
        conf = tomllib.load(f)
    for profile in conf.get("profile", {}).values():
        for o in profile.get("overrides", []):
            if o.get("priority", 0) > 0:
                exact.update(re.findall(r"test\(=([^)]+)\)", o.get("filter", "")))
                patterns += [re.compile(p) for p in re.findall(r"test\(/(.+?)/\)", o.get("filter", ""))]
    return exact, patterns


def is_long(name, long):
    exact, patterns = long
    return name in exact or any(p.search(name) for p in patterns)


def binaries_of(files, metadata):
    """{changed file: binary ids whose tests may be in it}: a test target's own files, a package's src/ for its lib and
    bins (their unit tests). Files of no one test target (tests/common/) have none"""
    out = {}
    for pkg in metadata["packages"]:
        root = os.path.dirname(pkg["manifest_path"])
        for t in pkg["targets"]:
            kind = t["kind"][0]
            src = os.path.relpath(t["src_path"], ROOT)
            if kind == "test":
                bid = f"{pkg['name']}::{t['name']}"
                own = [src]
                if os.path.basename(src) in ("main.rs", "mod.rs"):
                    own.append(os.path.dirname(src) + "/")
            elif kind in ("lib", "proc-macro", "bin"):
                bid = pkg["name"] if kind != "bin" else f"{pkg['name']}::bin/{t['name']}"
                own = [os.path.relpath(os.path.join(root, "src"), ROOT) + "/"]
            else:
                continue
            for f in files:
                if any(f == o or (o.endswith("/") and f.startswith(o)) for o in own):
                    out.setdefault(f, set()).add(bid)
    return out


def edited_fns(base, root=ROOT):
    """{file: names of the fns with a changed line} of the diff from base to HEAD"""
    diff = subprocess.run(["git", "diff", "-U0", "--no-color", "--no-ext-diff", base, "HEAD", "--", "*.rs"],
                          cwd=root, capture_output=True, text=True, check=True).stdout
    lines = {}
    file = None
    for l in diff.splitlines():
        if l.startswith("+++ "):
            file = l[6:] if l.startswith("+++ b/") else None
        elif file and (m := HUNK.match(l)):
            start, count = int(m.group(1)), int(m.group(2) or 1)
            # (a hunk that only removes lines is after line `start`: the fn around it)
            lines.setdefault(file, set()).update(range(start, start + max(count, 1)))
    out = {}
    for f, changed in lines.items():
        try:
            with open(os.path.join(root, f), errors="replace") as src:
                text = src.read().split("\n")
        except OSError:
            continue
        names = set()
        for n in changed:
            # (the nearest fn at or above the line: the one the line is in, or the one before it)
            for i in range(min(n, len(text)) - 1, -1, -1):
                if m := FN.match(text[i]):
                    names.add(m.group(1))
                    break
        out[f] = names
    return out


def choose(tests, failed, fns, bins, long, threads):
    """{test: why} of the tests (of the half's list) likely to fail: failed is the last run's failures, fns the edited
    fns by file, bins the binaries of each file"""
    failed = failed & set(tests)
    long_failed = [t for t in tests if t in failed and is_long(t[1], long)][:threads]
    chosen = {t: "failed in the last run" for t in tests
              if t in failed and (not is_long(t[1], long) or t in long_failed)}
    for f, names in sorted(fns.items()):
        if not names or f not in bins:
            continue
        name = re.compile(r"(^|::)(" + "|".join(sorted(map(re.escape, names))) + r")(::|$)")
        for t in tests:
            if t[0] in bins[f] and t not in chosen and name.search(t[1]) and not is_long(t[1], long):
                chosen[t] = f"edited in {f}"
    return chosen


def first(a):
    tests = read_tests(a.list)
    long = long_tests(os.path.join(ROOT, ".config", "nextest.toml"))
    try:
        fns = edited_fns(a.base)
    except subprocess.CalledProcessError as e:
        print(f"no diff from {a.base} ({e.stderr.strip()}): the edited tests are not known")
        fns = {}
    bins = {}
    if fns:
        meta = json.loads(subprocess.run(["cargo", "metadata", "--no-deps", "--format-version", "1", "--offline"],
                                         cwd=ROOT, capture_output=True, text=True, check=True).stdout)
        bins = binaries_of(list(fns), meta)
    chosen = choose(tests, read_failed(a.prev), fns, bins, long, a.threads)
    picked = [t for t in tests if t in chosen][:MOST]
    for t in picked:
        print(f"{t[0]} {t[1]}  ({chosen[t]})")
    print(f"{len(picked)} of the half's {len(tests)} tests first")
    if picked:
        with open(a.out, "w") as f:
            f.write(" | ".join(f"(binary_id(={b}) & test(={n}))" for b, n in picked) + "\n")
    elif os.path.exists(a.out):
        os.remove(a.out)


def record(a):
    failed = read_failed(a.prev)
    if a.list and os.path.exists(a.list):
        failed &= set(read_tests(a.list))
    for log in a.log:
        if os.path.exists(log):
            for t, passed in results(log).items():
                (failed.discard if passed else failed.add)(t)
    os.makedirs(os.path.dirname(os.path.abspath(a.out)), exist_ok=True)
    with open(a.out, "w") as f:
        f.writelines(f"{b} {n}\n" for b, n in sorted(failed))
    print(f"{len(failed)} failed: {a.out}")
    for b, n in sorted(failed):
        print(f"  {b} {n}")


def main():
    ap = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    sub = ap.add_subparsers(dest="cmd", required=True)
    f = sub.add_parser("first")
    f.add_argument("--list", required=True)
    f.add_argument("--base", required=True)
    f.add_argument("--prev", action="append", default=[])
    f.add_argument("--threads", type=int, default=os.cpu_count() or 4)
    f.add_argument("--out", required=True)
    r = sub.add_parser("record")
    r.add_argument("--list")
    r.add_argument("--prev", action="append", default=[])
    r.add_argument("--log", action="append", required=True)
    r.add_argument("--out", required=True)
    a = ap.parse_args()
    first(a) if a.cmd == "first" else record(a)


if __name__ == "__main__":
    sys.exit(main())
