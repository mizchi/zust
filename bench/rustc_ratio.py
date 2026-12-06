#!/usr/bin/env python3
"""How many times faster (or smaller) zustc is than rustc, on the same machine, and the floors those ratios must stay
above (bench/rustc_ratio.txt).

usage: python3 bench/rustc_ratio.py measure [--out PATH] [--reps N] [--quick] [--only GROUPS]
       python3 bench/rustc_ratio.py merge FILE.. [--out PATH]   (the files of `measure --only` runs, as one)
       python3 bench/rustc_ratio.py check FLOORS --head PATH [--env ENV]
       python3 bench/rustc_ratio.py raise FLOORS --head PATH [--env ENV] [--sha SHA]
       (from the repository root, after `cargo build --release -p zustc -p zago`; the scenarios need the network)

The KPI ratchet (bench/kpi_ratchet.py) holds zustc to its own past: instruction counts, which do not move with the
machine. It cannot see rustc getting faster, or zustc falling behind on code the generated programs do not look like.
This holds zustc to rustc: each metric is rustc's time (or size) divided by zustc's, measured one after the other on
one machine, so the machine's speed mostly cancels out. A ratio above 1 is zustc ahead. A zustc time under 10 ms
counts as 10 ms (a no-op build takes 2: there the runner's noise would be most of the ratio).

  gen1000 *            one file of 1000 generated functions (bench/gen.py): zustc against rustc -Cincremental
  deps *               56 crates, 6 of them real (bench/deps_bench.py --mids 50): zustc build against cargo
  <project> *          real crates (bench/scenarios.py): zago build against cargo build

`check` fails when a ratio is below its floor. `raise` lifts each floor to 80% of what was measured when that is
higher (the 20% is room for the noise of wall-clock times on a shared runner); a floor never goes down. A ratio below
1 has a floor too: it is a place where zustc is behind, and the floor keeps it from falling further while it is fixed.
The floors hold in the `env` they were measured in (rustc's version and the number of CPUs): in another one, `check`
passes and `raise` sets every floor anew.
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
SCENARIO_METRICS = ["cold", "no-op", "body", "generic", "app"]


def environment():
    """rustc's version and the number of CPUs. Not the CPU's model: the workflow measures each group on a runner of its
    own, and GitHub's runners of one run have different models; each ratio is of two compilers on one runner"""
    rustc = subprocess.run(["rustc", "--version"], capture_output=True, text=True).stdout.strip()
    return f"{rustc} | {os.cpu_count()} CPUs"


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
        open(src, "w").write(subprocess.run([sys.executable, os.path.join(ROOT, "bench/gen.py"), "1000", str(v)],
                                            capture_output=True, text=True, check=True).stdout)

    def tool(build, store):
        colds, rss = [], []
        for _ in range(reps):
            for p in store:
                shutil.rmtree(p, ignore_errors=True) if os.path.isdir(p) else (os.path.exists(p) and os.remove(p))
            write(0)
            t, m = timed(build)
            colds.append(t)
            rss.append(m)
        disk = sum(du(p) for p in store if os.path.exists(p))
        noop = statistics.median(timed(build)[0] for _ in range(reps))
        edits = []
        for k in range(1, reps + 1):
            write(k)
            edits.append(timed(build)[0])
        return {"cold": statistics.median(colds), "no-op": noop, "edit": statistics.median(edits),
                "peak RSS": statistics.median(rss), "disk": disk}

    exe = os.path.join(d, "z")
    z = tool([ZUSTC, src, "-o", exe], [exe + ".cache", exe + ".o", exe + ".stamp"])
    exe, inc = os.path.join(d, "r"), os.path.join(d, "r-incr")
    r = tool(["rustc", "--edition", "2021", "-Awarnings", "-Cincremental=" + inc, src, "-o", exe], [inc])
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
    return {k: round(v, 3) for k, v in out.items()}


GROUPS = ["gen1000", "deps"] + SCENARIO_PROJECTS


def measure(a):
    only = ["gen1000"] if a.quick else GROUPS if a.only is None else a.only.split(",")
    if any(g not in GROUPS for g in only):
        sys.exit(f"--only takes {','.join(GROUPS)}")
    raw = {}
    if "gen1000" in only:
        raw["gen1000"] = gen1000(a.reps)
    if "deps" in only:
        raw["deps"] = deps(a.reps)
    projects = [p for p in SCENARIO_PROJECTS if p in only]
    if projects:
        raw["scenarios"] = scenarios(a.reps, projects)
    report({"env": environment(), "ratios": ratios_of(raw), "raw": raw}, a.out)


def merge(a):
    """The files of `measure --only` runs (on runners side by side) as one: each group's ratios come from one runner"""
    parts = [json.load(open(f)) for f in a.files]
    envs = sorted(set(p["env"] for p in parts))
    if len(envs) > 1:
        sys.exit(f"measured in different environments: {envs}")
    raw = {}
    for p in parts:
        for k, v in p["raw"].items():
            raw[k] = dict(raw.get(k, {}), **v) if k == "scenarios" else v
    report({"env": envs[0], "ratios": ratios_of(raw), "raw": raw}, a.out)


def report(res, out):
    if out:
        json.dump(res, open(out, "w"), indent=1)
    print(f"env: {res['env']}")
    print("| metric | rustc / zustc |")
    print("|---|---:|")
    for k, v in res["ratios"].items():
        print(f"| {k} | {v:.2f}x |")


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
        print(f"| {k} | {v:.2f}x | {floor:.2f}x | {'**below the floor**' if bad else ''} |")
        if bad:
            print(f"::error::{k}: rustc / zustc is {v:.2f}, below its floor {floor:.2f} (bench/rustc_ratio.txt)", file=sys.stderr)
    for k in sorted(set(head["ratios"]) - set(floors)):
        print(f"| {k} | {head['ratios'][k]:.2f}x | - | no floor yet |")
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


def main():
    ap = argparse.ArgumentParser()
    sub = ap.add_subparsers(dest="cmd", required=True)
    m = sub.add_parser("measure")
    m.add_argument("--out")
    m.add_argument("--reps", type=int, default=3)
    m.add_argument("--quick", action="store_true", help="gen1000 only")
    # (the rustc ratio workflow measures each group on a runner of its own, then `merge`s what they wrote)
    m.add_argument("--only", help=f"comma-separated groups: {','.join(GROUPS)}")
    g = sub.add_parser("merge")
    g.add_argument("files", nargs="+")
    g.add_argument("--out")
    for name in ("check", "raise"):
        c = sub.add_parser(name)
        c.add_argument("floors")
        c.add_argument("--head", required=True)
        c.add_argument("--env")
        c.add_argument("--sha")
    a = ap.parse_args()
    if a.cmd in ("measure", "merge"):
        (measure if a.cmd == "measure" else merge)(a)
        return 0
    return check(a) if a.cmd == "check" else raise_floors(a)


if __name__ == "__main__":
    sys.exit(main())
