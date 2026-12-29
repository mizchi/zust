#!/usr/bin/env python3
"""How many times faster (or smaller) zustc is than rustc, on the same machine, and the floors those ratios must stay
above (bench/rustc_ratio.txt).

usage: python3 bench/rustc_ratio.py measure [--out PATH] [--reps N] [--quick]
       python3 bench/rustc_ratio.py check FLOORS --head PATH [--env ENV]
       python3 bench/rustc_ratio.py raise FLOORS --head PATH [--env ENV] [--sha SHA]
       python3 bench/rustc_ratio.py site --head PATH --out PATH [--sha SHA] [--url URL]
       (from the repository root, after `cargo build --release -p zustc -p zago`; the scenarios need the network)

The KPI ratchet (bench/kpi_ratchet.py) holds zustc to its own past: instruction counts, which do not move with the
machine. It cannot see rustc getting faster, or zustc falling behind on code the generated programs do not look like.
This holds zustc to rustc: each metric is rustc's time (or size) divided by zustc's, measured one after the other on
one machine, so the machine's speed mostly cancels out. A ratio above 1 is zustc ahead. A zustc time under 10 ms
counts as 10 ms (a no-op build takes 2: there the runner's noise would be most of the ratio).

  gen1000 *            one file of 1000 generated functions (bench/gen.py): zustc against rustc -Cincremental
  deps *               56 crates, 6 of them real (bench/deps_bench.py --mids 50): zustc build against cargo
  <project> *          real crates (bench/scenarios.py): zago build (check, test) against cargo's
  rw <app> *           real apps on crates.io (bench/realworld.py): zago build (check, test) against cargo's

Each gen1000 cold build starts in an empty output directory. Disk usage is the total size of all files there
after the last cold build except for the executable. No-op and edit runs keep the preceding build's artifacts.

Every edit of the development loop has a metric: an edit to a function's body, its signature, a struct's fields, a
comment, a type error and its fix, `check` and `test`. The summary line counts the paths where zustc is ahead.

`check` fails when a ratio is below its floor. `raise` lifts each floor to 80% of what was measured when that is
higher (the 20% is room for the noise of wall-clock times on a shared runner); a floor never goes down. A ratio below
1 has a floor too: it is a place where zustc is behind, and the floor keeps it from falling further while it is fixed.
The floors hold in the `env` they were measured in (rustc's version and the machine's CPUs): in another one, `check`
passes and `raise` sets every floor anew.

`site` writes a measurement as one run of the /compare/ page (site/compare/data/rustc_ratio.json): each program's
times by tool and scenario, under the names the page uses. The workflow commits it on main after each measurement,
the floors met or not, and the Pages workflow publishes it.
"""
import argparse
import json
import os
import re
import shutil
import statistics
import subprocess
import sys
import time

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
sys.path.insert(0, os.path.join(ROOT, "bench"))
ZUSTC = os.path.join(ROOT, "target/release/zustc")
W = os.path.join(ROOT, "out/rustc_ratio")
MARGIN = 0.8
# (a zustc time below this counts as this much: a no-op build takes 2 ms, where a runner's noise alone would move the
# ratio by half)
MIN_MS = 10.0
SCENARIO_PROJECTS = ["base64", "hashbrown", "rand", "syn"]
SCENARIO_METRICS = ["cold", "no-op", "body", "generic", "add-fn", "comment", "sig", "field", "app", "error", "fix",
                    "check", "test", "revert"]
REALWORLD_APPS = ["async", "derive", "errors", "service", "workspace"]


def environment():
    rustc = subprocess.run(["rustc", "--version"], capture_output=True, text=True).stdout.strip()
    model = ""
    try:
        model = next((l.split(":", 1)[1].strip() for l in open("/proc/cpuinfo") if l.startswith("model name")), "")
    except OSError:
        pass
    return f"{rustc} | {os.cpu_count()} CPUs {model}".strip()


def timed(cmd, cwd=None, env=None):
    """(ms, peak RSS of the process in KiB)"""
    t = time.perf_counter()
    p = subprocess.Popen(cmd, cwd=cwd, env=env, stdout=subprocess.DEVNULL, stderr=subprocess.PIPE)
    _, status, ru = os.wait4(p.pid, 0)
    dt = (time.perf_counter() - t) * 1e3
    err = p.stderr.read().decode(errors="replace")
    p.stderr.close()
    if os.waitstatus_to_exitcode(status) != 0:
        raise RuntimeError(f"{' '.join(cmd)} failed:\n{err[-2000:]}")
    return dt, ru.ru_maxrss


def du(path):
    if os.path.isfile(path):
        return os.path.getsize(path)
    return sum(os.path.getsize(os.path.join(d, f)) for d, _, fs in os.walk(path) for f in fs)


def gen1000(reps):
    d = os.path.join(W, "gen1000")
    shutil.rmtree(d, ignore_errors=True)
    os.makedirs(d)
    src = os.path.join(d, "p.rs")

    def write(v):
        with open(src, "w") as f:
            subprocess.run([sys.executable, os.path.join(ROOT, "bench/gen.py"), "1000", str(v)], stdout=f, check=True)

    def tool(build, exe):
        # Give each cold sample an empty output directory. Deleting just
        # the primary cache can leave a valid object or program image.
        store = os.path.dirname(exe)
        colds, rss = [], []
        for _ in range(reps):
            if os.path.isdir(store):
                shutil.rmtree(store)
            os.makedirs(store)
            write(0)
            t, m = timed(build)
            colds.append(t)
            rss.append(m)
        # Count every incremental artifact, including sidecars. The
        # source is outside this directory. Exclude the executable on both sides.
        disk = du(store) - os.path.getsize(exe)
        noop = statistics.median(timed(build)[0] for _ in range(reps))
        edits = []
        for k in range(1, reps + 1):
            write(k)
            edits.append(timed(build)[0])
        return {"cold": statistics.median(colds), "no-op": noop, "edit": statistics.median(edits),
                "peak RSS": statistics.median(rss), "disk": disk}

    exe = os.path.join(d, "zustc", "p")
    z = tool([ZUSTC, src, "-o", exe], exe)
    exe, inc = os.path.join(d, "rustc", "p"), os.path.join(d, "rustc", "r-incr")
    r = tool(["rustc", "--edition", "2021", "-Awarnings", "-Cincremental=" + inc, src, "-o", exe], exe)
    return {"zustc": z, "rustc": r}


def deps(reps):
    p = subprocess.run([sys.executable, os.path.join(ROOT, "bench/deps_bench.py"), "--mids", "50", "--reps", str(reps)],
                       cwd=ROOT, capture_output=True, text=True)
    if p.returncode != 0:
        raise RuntimeError(p.stdout[-2000:] + p.stderr[-2000:])
    if "OUTPUT DIFFERS" in p.stdout:
        raise RuntimeError("deps_bench: zustc's and cargo's programs print different output")
    raw = {}
    for m in re.finditer(r"^\| (\S+) \| (\d+) ms \| (\d+) ms \|$", p.stdout, re.M):
        raw[m.group(1)] = {"zustc": int(m.group(2)), "cargo": int(m.group(3))}
    if not raw:
        raise RuntimeError("deps_bench printed no table:\n" + p.stdout[-2000:])
    return raw


def scenarios(reps, projects):
    import scenarios as sc
    env = sc.clean_env()
    raw = {}
    for project in projects:
        r = sc.measure(project, reps, env)
        if not all(r["same_output"].values()):
            raise RuntimeError(f"{project}: zago's and cargo's programs print different output: {r['same_output']}")
        raw[project] = r
    return raw


def realworld(reps, apps):
    import realworld as rw
    raw = {}
    for app in apps:
        z = rw.measure(app, reps, False)
        c = rw.measure_tool(app, reps, "cargo")
        for side, r in (("zago", z), ("cargo", c)):
            if r["run"] != "pass":
                raise RuntimeError(f"{app}: {side}'s program: {r['run']}")
        raw[app] = {"zago": dict(z["times"], cold=z["cold_ms"]), "cargo": dict(c["times"], cold=c["cold_ms"])}
    return raw


def ratios_of(raw):
    """rustc's side over zustc's, per metric (times: zustc's side at least MIN_MS)"""
    t = lambda rustc, zustc: rustc / max(zustc, MIN_MS)
    out = {}
    if "gen1000" in raw:
        z, r = raw["gen1000"]["zustc"], raw["gen1000"]["rustc"]
        for k in z:
            out[f"gen1000 {k}"] = t(r[k], z[k]) if k in ("cold", "no-op", "edit") else r[k] / max(z[k], 1)
    for step, v in raw.get("deps", {}).items():
        out[f"deps {step}"] = t(v["cargo"], v["zustc"])
    for project, r in raw.get("scenarios", {}).items():
        for m in SCENARIO_METRICS:
            out[f"{project} {m}"] = t(r["times"]["cargo"][m], r["times"]["zago"][m])
    for app, r in raw.get("realworld", {}).items():
        for m in sorted(r["zago"].keys() & r["cargo"].keys()):
            out[f"rw {app} {m}"] = t(r["cargo"][m], r["zago"][m])
    return {k: round(v, 3) for k, v in out.items()}


def measure(a):
    raw = {"gen1000": gen1000(a.reps)}
    if not a.quick:
        raw["deps"] = deps(a.reps)
        raw["scenarios"] = scenarios(a.reps, SCENARIO_PROJECTS)
        raw["realworld"] = realworld(a.reps, REALWORLD_APPS)
    commit = subprocess.run(["git", "rev-parse", "--short=8", "HEAD"], cwd=ROOT, capture_output=True, text=True).stdout.strip()
    res = {"env": environment(), "date": time.strftime("%Y-%m-%d %H:%M UTC", time.gmtime()), "commit": commit,
           "reps": a.reps, "ratios": ratios_of(raw), "raw": raw}
    if a.out:
        json.dump(res, open(a.out, "w"), indent=1)
    print(f"env: {res['env']}")
    print("| metric | rustc / zustc |")
    print("|---|---:|")
    for k, v in res["ratios"].items():
        print(f"| {k} | {format_ratio(v)} |")
    print()
    print(summary(res["ratios"]))


def format_ratio(value):
    """Keep a small lead or shortfall visible at the 1x boundary."""
    text = f"{value:.2f}"
    if text == "1.00" and value != 1:
        text = f"{value:.4f}"
        if text == "1.0000":
            return "<1x" if value < 1 else ">1x"
    return text + "x"


def summary(ratios, *, details=True):
    """zustc ahead (a ratio above 1) on how many of the time metrics (sizes and memory left out)"""
    times = {k: v for k, v in ratios.items() if not k.endswith((" disk", " peak RSS"))}
    ahead = sum(1 for v in times.values() if v > 1)
    behind = sorted((v, k) for k, v in times.items() if v < 1)
    tied = sorted(k for k, v in times.items() if v == 1)
    out = f"zustc ahead on {ahead} of {len(times)} paths"
    if not details:
        return out
    if behind:
        out += " · behind on " + ", ".join(f"{k} ({format_ratio(v)})" for v, k in behind)
    if tied:
        out += " · tied on " + ", ".join(tied)
    return out


def read_floors(path):
    env, floors, lines = None, {}, []
    for line in open(path):
        lines.append(line)
        if line.startswith("#") or not line.strip():
            continue
        parts = line.rstrip("\n").split("\t")
        if parts[0] == "env":
            env = parts[1]
        else:
            floors[parts[0]] = (float(parts[1]), parts[2] if len(parts) > 2 else "")
    return env, floors, lines


def write_floors(path, env, floors):
    head = [l for l in open(path) if l.startswith("#")]
    with open(path, "w") as f:
        f.writelines(head)
        f.write(f"env\t{env}\n")
        for k in sorted(floors):
            v, sha = floors[k]
            f.write(f"{k}\t{v:.2f}\t{sha}\n")


def check(a):
    env, floors, _ = read_floors(a.floors)
    head = json.load(open(a.head))
    now_env = a.env or head["env"]
    if env != now_env:
        print(f"the floors were measured in `{env}`, this is `{now_env}`: nothing is checked")
        return 0
    status = 0
    print("| metric | measured | floor | |")
    print("|---|---:|---:|---|")
    for k, (floor, _) in sorted(floors.items()):
        v = head["ratios"].get(k)
        if v is None:
            print(f"| {k} | - | {floor:.2f} | not measured |")
            continue
        bad = v < floor
        status |= bad
        print(f"| {k} | {format_ratio(v)} | {floor:.2f}x | {'**below the floor**' if bad else ''} |")
        if bad:
            print(f"::error::{k}: rustc / zustc is {format_ratio(v)}, below its floor {floor:.2f} (bench/rustc_ratio.txt)", file=sys.stderr)
    for k in sorted(set(head["ratios"]) - set(floors)):
        print(f"| {k} | {format_ratio(head['ratios'][k])} | - | no floor yet |")
    return status


def raise_floors(a):
    env, floors, _ = read_floors(a.floors)
    head = json.load(open(a.head))
    now_env = a.env or head["env"]
    anew = env != now_env
    new = {} if anew else dict(floors)
    changed = []
    for k, v in head["ratios"].items():
        f = round(v * MARGIN, 2)
        old = new.get(k, (None, ""))[0]
        if old is None or f > old:
            new[k] = (f, a.sha or "")
            changed.append((k, old, f))
    write_floors(a.floors, now_env, new)
    if anew:
        print(f"new environment `{now_env}` (was `{env}`): every floor set anew")
    for k, old, f in changed:
        print(f"{k}: {'-' if old is None else f'{old:.2f}'} -> {f:.2f}")
    return 0


# The page's scenario names (site/compare/data/compare.json) for the measured ones that differ: deps_bench.py's steps,
# realworld.py's edits, gen1000's edit (the body of one function)
SITE_DEPS = {"noop": "no-op", "low-body": "body", "low-sig": "sig", "app-body": "app"}
SITE_RW = {"edit-app": "app", "edit-type": "type", "edit-field": "field"}
SITE_GEN = {"edit": "body"}
SITE_NOTES = {"deps body": "an edit of a low crate's body", "deps sig": "an edit of a low crate's signature",
              "deps app": "an edit of the app's body", "gen1000 body": "the body of one function (f500)"}


def site_run(head, sha=None, url=None):
    """one run of the /compare/ page from a measurement: {row: {tool: {scenario: ms}}}, zust's side as `zust`, rustc
    through cargo as `cargo` and rustc on one file as `rustc` (sizes and memory left out)"""
    raw = head.get("raw", {})
    times = {}

    def put(row, tool, values, names=None):
        names = names or {}
        # The page computes the ratios from these times. Round only for display.
        times.setdefault(row, {})[tool] = {names.get(k, k): v for k, v in values.items()
                                           if k not in ("disk", "peak RSS") and isinstance(v, (int, float))}

    if "gen1000" in raw:
        put("gen1000", "zust", raw["gen1000"]["zustc"], SITE_GEN)
        put("gen1000", "rustc", raw["gen1000"]["rustc"], SITE_GEN)
    if raw.get("deps"):
        put("deps", "zust", {k: v["zustc"] for k, v in raw["deps"].items()}, SITE_DEPS)
        put("deps", "cargo", {k: v["cargo"] for k, v in raw["deps"].items()}, SITE_DEPS)
    for project, r in raw.get("scenarios", {}).items():
        put(project, "zust", r["times"]["zago"])
        put(project, "cargo", r["times"]["cargo"])
    for app, r in raw.get("realworld", {}).items():
        put(app, "zust", r["zago"], SITE_RW)
        put(app, "cargo", r["cargo"], SITE_RW)
    env = head.get("env", "")
    reps = head.get("reps")
    return {
        "id": "rustc-ratio",
        "date": head.get("date") or time.strftime("%Y-%m-%d %H:%M UTC", time.gmtime()),
        "commit": sha or head.get("commit", ""),
        "machine": "; ".join(x for x in [env.replace(" | ", "; "), "a GitHub Actions runner",
                                         f"medians of {reps}" if reps else ""] if x),
        "source": "the weekly rustc ratio workflow (bench/rustc_ratio.py)",
        "url": url or "https://github.com/mizchi/zust/actions/workflows/rustc-ratio.yml",
        "summary": summary(head.get("ratios", {}), details=False),
        "notes": {k: v for k, v in SITE_NOTES.items() if k.split()[0] in times},
        "times": times,
    }


def site(a):
    run = site_run(json.load(open(a.head)), a.sha, a.url)
    with open(a.out, "w") as f:
        json.dump(run, f, indent=1, ensure_ascii=False)
        f.write("\n")
    n = sum(len(v) for row in run["times"].values() for t, v in row.items() if t == "zust")
    print(f"{a.out}: {len(run['times'])} programs, {n} of zust's times, {run['date']}")
    return 0


def main():
    ap = argparse.ArgumentParser()
    sub = ap.add_subparsers(dest="cmd", required=True)
    m = sub.add_parser("measure")
    m.add_argument("--out")
    m.add_argument("--reps", type=int, default=3)
    m.add_argument("--quick", action="store_true", help="gen1000 only")
    for name in ("check", "raise"):
        c = sub.add_parser(name)
        c.add_argument("floors")
        c.add_argument("--head", required=True)
        c.add_argument("--env")
        c.add_argument("--sha")
    s = sub.add_parser("site")
    s.add_argument("--head", required=True)
    s.add_argument("--out", required=True)
    s.add_argument("--sha")
    s.add_argument("--url")
    a = ap.parse_args()
    if a.cmd == "measure":
        measure(a)
        return 0
    if a.cmd == "site":
        return site(a)
    return check(a) if a.cmd == "check" else raise_floors(a)


if __name__ == "__main__":
    sys.exit(main())
