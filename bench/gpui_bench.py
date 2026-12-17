#!/usr/bin/env python3
"""The edit loop of a gpui application (gpui 0.3.0 on X11/Wayland, wgpu renderer), from the first build to edits of
one view, at several sizes: how long the first build takes, how long each rebuild takes, and how both grow with the
app. bench/gpui_gen.py generates the apps; each has N views (one file each) and ~70 lines per view.

usage: python3 bench/gpui_bench.py [--sizes 10,100,1000] [--crates K] [--tools cargo,zago] [--reps N]
                                   [--profile default|lean] [--linker lld|mold] [--cold] [--run]
                                   [--json PATH] [--markdown PATH]
       (from the repository root, after `cargo build --release -p zustc -p zago`; the first time,
        `cargo fetch --manifest-path <a generated app>/Cargo.toml` needs the network; X11 and Wayland's -dev packages
        (libxkbcommon-x11-dev, libwayland-dev, libxcb1-dev, libfontconfig1-dev) for the build scripts' pkg-config probes)

Every app of one tool shares a target directory (WORK/<tool>-target, $ZUST_GPUI_WORK or ~/.cache/zust-gpui), so
that the ~440 crates gpui depends on are built once. (Every generated app is the package `gpui-app` at the root of its
workspace, which cargo hashes the same in every app: app-cold's `cargo clean -p` is what keeps one app's build from
being taken for another's.)

  cold       (--cold) the first build of the first size, from an empty target directory: every crate of the graph
  app-cold   the app's own crates built anew (`cargo clean -p`) with every dependency built: a new app, or a clean
  no-op      the same build again
  body       a line of one view's `render` changed (its format string): the edit one makes most
  child      an element added to one view's tree (`.child(div().child(..))`)
  field      a field added to one view's struct and set in its constructor: the type changes
  view       a new view (a file of its own, `pub mod` and a `cx.new(..)` of it)
  error      a type error in one view's `render`: the time until the build fails with it
  fix        the error taken out: the build after it
  check      `cargo check` / `zago check` after a body edit (what an editor runs on save)

The edited view is the one in the middle (N/2). Each edit is made, built (timed), and undone, and the build after the
undo is not timed; with --reps R each repetition writes a different text, so no build finds its edit in a cache.
Times are medians, with the peak RSS of the build (the largest process: rustc, or zago) and, after the last build, the
size of the binary and of the target directory.

--profile lean adds `[profile.dev] debug = "line-tables-only"` and `[profile.dev.package."*"] debug = false` to the
app's Cargo.toml (zago ignores profiles: its output has no debug info); --linker mold links with mold (`-C
link-arg=-fuse-ld=mold`; cargo only). --run starts each app's binary under Xvfb (xvfb-run) with BENCH_QUIT=1 and checks
that it prints `views rendered: N`.
"""
import argparse
import json
import os
import shutil
import statistics
import subprocess
import sys
import time

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
sys.path.insert(0, os.path.join(ROOT, "bench"))
import gpui_gen  # noqa: E402

ZAGO = os.environ.get("ZAGO") or os.path.join(os.environ.get("CARGO_TARGET_DIR") or os.path.join(ROOT, "target"), "release/zago")
WORK = os.environ.get("ZUST_GPUI_WORK") or os.path.expanduser("~/.cache/zust-gpui")
SCENARIOS = ["app-cold", "no-op", "body", "child", "field", "view", "error", "fix", "check"]
LEAN = '\n[profile.dev]\ndebug = "line-tables-only"\n\n[profile.dev.package."*"]\ndebug = false\n'


def env_for(tool, target, linker):
    env = dict(os.environ)
    for k in ("RUSTC_WRAPPER", "RUSTC_WORKSPACE_WRAPPER", "ZUST_STORE", "CARGO_BUILD_RUSTC_WRAPPER", "CARGO_INCREMENTAL",
              "CARGO_BUILD_TARGET_DIR", "RUSTFLAGS"):
        env.pop(k, None)
    env["CARGO_TARGET_DIR"] = target
    if linker == "mold" and tool == "cargo":
        env["RUSTFLAGS"] = "-C link-arg=-fuse-ld=mold"
    return env


def run(cmd, cwd, env, timeout=7200):
    """(exit code, output)"""
    p = subprocess.Popen(cmd, cwd=cwd, env=env, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True)
    try:
        out, _ = p.communicate(timeout=timeout)
    except subprocess.TimeoutExpired:
        p.kill()
        out, _ = p.communicate()
        return -9, out + "\n(timeout)"
    return p.returncode, out


def build_cmd(tool, what="build"):
    if tool == "cargo":
        return ["cargo", what, "--offline", "--locked", "-q"]
    return [ZAGO, what, "--offline"]


def measured(tool, app, env, what="build"):
    """One build: (milliseconds, peak RSS in KiB, exit code, output). It runs under a helper process whose
    RUSAGE_CHILDREN is then the largest process of that build alone (rustc, the linker, or zago)"""
    helper = ("import os,resource,subprocess,sys,json,time;t=time.perf_counter();"
              "p=subprocess.run(sys.argv[1:],stdout=subprocess.PIPE,stderr=subprocess.STDOUT,text=True);"
              "dt=(time.perf_counter()-t)*1e3;"
              "r=resource.getrusage(resource.RUSAGE_CHILDREN).ru_maxrss;"
              "sys.stdout.write(p.stdout);print('\\n@@'+json.dumps([dt,r,p.returncode]))")
    code, out = run([sys.executable, "-c", helper] + build_cmd(tool, what), app, env)
    tail = out.rsplit("\n@@", 1)
    if len(tail) < 2:
        return 0.0, 0, code or -1, out
    dt, rss, code = json.loads(tail[1])
    return dt, rss, code, tail[0]


def first_error(out):
    for line in out.splitlines():
        if line.startswith("error"):
            return line[:300]
    return out.strip().splitlines()[-1][:300] if out.strip() else ""


class Edits:
    """The edits of one view of an app (the view in the middle), each undone by restore()"""

    def __init__(self, app, n, crates):
        self.app, self.n, self.crates = app, n, crates
        self.k = n // 2
        self.file = gpui_gen.view_file(app, self.k, crates)
        self.saved = {}

    def _save(self, path):
        if path not in self.saved:
            self.saved[path] = open(path).read() if os.path.exists(path) else None

    def _sub(self, path, old, new):
        self._save(path)
        s = open(path).read()
        assert old in s, (path, old)
        with open(path, "w") as f:
            f.write(s.replace(old, new, 1))

    def restore(self):
        for path, text in self.saved.items():
            if text is None:
                os.remove(path)
            else:
                with open(path, "w") as f:
                    f.write(text)
        self.saved = {}

    def apply(self, scenario, rep):
        k = self.k
        if scenario in ("body", "check"):
            self._sub(self.file, 'format!("{}: {}", self.title, self.count)',
                      f'format!("{{}}: {{}} (edit {rep})", self.title, self.count)')
        elif scenario == "child":
            self._sub(self.file, "            .p_2()\n", f'            .p_2()\n            .child(div().child("added {rep}"))\n')
        elif scenario == "field":
            self._sub(self.file, "    count: usize,\n", f"    count: usize,\n    extra_{rep}: u32,\n")
            self._sub(self.file, "            count: 0,\n", f"            count: {rep},\n            extra_{rep}: {rep},\n")
            self._sub(self.file, "self.count % 2 == 0", f"(self.count + self.extra_{rep} as usize) % 2 == 0")
        elif scenario == "view":
            new = self.n + rep
            src = gpui_gen.VIEW.format(k=new, counter="crate::RENDERED")
            path = os.path.join(os.path.dirname(self.file), f"v{new}.rs")
            self._save(path)
            with open(path, "w") as f:
                f.write(src)
            mod = os.path.join(os.path.dirname(self.file), "lib.rs" if self.crates else "mod.rs")
            self._sub(mod, f"pub mod v{k};\n", f"pub mod v{k};\npub mod v{new};\n")
            self._sub(mod, f"    views.push(cx.new(|_| v{k}::View{k}::new()).into());\n",
                      f"    views.push(cx.new(|_| v{k}::View{k}::new()).into());\n"
                      f"    views.push(cx.new(|_| v{new}::View{new}::new()).into());\n")
        elif scenario == "error":
            self._sub(self.file, "        div()\n            .flex()", f'        let _: u32 = "zust {rep}";\n        div()\n            .flex()')
        else:
            raise ValueError(scenario)


def du(path):
    total = 0
    for root, _, files in os.walk(path):
        for f in files:
            try:
                total += os.lstat(os.path.join(root, f)).st_size
            except OSError:
                pass
    return total


def binary(tool, target):
    return os.path.join(target, "debug/gpui-app") if tool == "cargo" else os.path.join(target, "zust/debug/gpui-app")


def smoke(exe, n):
    if not shutil.which("xvfb-run"):
        return "no xvfb-run"
    env = dict(os.environ, BENCH_QUIT="1")
    try:
        p = subprocess.run(["xvfb-run", "-a", exe], capture_output=True, text=True, env=env, timeout=120)
    except subprocess.TimeoutExpired:
        return "timeout"
    want = f"views rendered: {n}"
    return "pass" if want in p.stdout else f"fail ({p.returncode}): {(p.stdout + p.stderr).strip()[-200:]}"


def app_crates(n, crates):
    return ["gpui-app"] + [f"views_{i}" for i in range(min(crates, n))] if crates else ["gpui-app"]


def bench_app(tool, n, a, target, log):
    name = f"n{n}" + (f"-c{a.crates}" if a.crates else "")
    app = os.path.join(WORK, f"{tool}-{name}")
    gpui_gen.generate(n, app, a.crates)
    if a.profile == "lean":
        with open(os.path.join(app, "Cargo.toml"), "a") as f:
            f.write(LEAN)
    lines = sum(open(os.path.join(r, f)).read().count("\n") for r, _, fs in os.walk(app) for f in fs if f.endswith(".rs"))
    env = env_for(tool, target, a.linker)
    res = {"tool": tool, "n": n, "crates": a.crates, "lines": lines, "times": {}, "rss": {}, "errors": {}}
    print(f"== {tool} {name} ({lines} lines)", file=log, flush=True)

    def build(scenario, what="build", expect_ok=True):
        dt, rss, code, out = measured(tool, app, env, what)
        ok = (code == 0) == expect_ok
        print(f"  {scenario}: {dt:.0f} ms, {rss / 1024:.0f} MiB{'' if ok else ' FAILED: ' + first_error(out)}", file=log, flush=True)
        if not ok:
            res["errors"].setdefault(scenario, first_error(out))
        return dt, rss, ok

    # app-cold: the app's crates built anew, the dependencies as they are
    if tool == "cargo":
        subprocess.run(["cargo", "clean", "--offline", "-q"] + sum((["-p", c] for c in app_crates(n, a.crates)), []),
                       cwd=app, env=env, capture_output=True)
    dt, rss, ok = build("app-cold")
    res["times"]["app-cold"], res["rss"]["app-cold"] = dt, rss
    if not ok:
        return res
    exe = binary(tool, target)
    res["binary"] = os.path.getsize(exe) if os.path.exists(exe) else None
    if a.run:
        res["run"] = smoke(exe, n)
        print(f"  run: {res['run']}", file=log, flush=True)
    # (cargo check builds the dependencies' metadata of its own the first time: not part of an edit's check)
    build("check (warm-up)", what="check")
    samples = {s: [] for s in SCENARIOS[1:]}
    rss_of = {s: 0 for s in SCENARIOS[1:]}
    edits = Edits(app, n, a.crates)
    for rep in range(1, a.reps + 1):
        dt, rss, ok = build("no-op")
        samples["no-op"].append(dt)
        rss_of["no-op"] = max(rss_of["no-op"], rss)
        for s in ["body", "child", "field", "view"]:
            edits.apply(s, rep)
            dt, rss, ok = build(s)
            if ok:
                samples[s].append(dt)
                rss_of[s] = max(rss_of[s], rss)
            edits.restore()
            build(f"{s} (undo)")
        edits.apply("error", rep)
        dt, rss, ok = build("error", expect_ok=False)
        if ok:
            samples["error"].append(dt)
        edits.restore()
        dt, rss, ok = build("fix")
        if ok:
            samples["fix"].append(dt)
        edits.apply("check", rep)
        dt, rss, ok = build("check", what="check")
        if ok:
            samples["check"].append(dt)
            rss_of["check"] = max(rss_of["check"], rss)
        edits.restore()
        build("check (undo)")
    for s, v in samples.items():
        if v:
            res["times"][s] = statistics.median(v)
            res["rss"][s] = rss_of[s]
    res["target"] = du(target)
    return res


def fmt_ms(ms):
    if ms is None:
        return ""
    return f"{ms / 1000:.1f} s" if ms >= 10000 else f"{ms / 1000:.2f} s" if ms >= 1000 else f"{ms:.0f} ms"


def markdown(results, cold):
    out = []
    if cold:
        out.append("| tool | cold (every crate) | peak RSS | target dir |")
        out.append("|---|---:|---:|---:|")
        for c in cold:
            err = f" (fails: {c['error']})" if c.get("error") else ""
            out.append(f"| {c['tool']} | {fmt_ms(c['ms'])}{err} | {c['rss'] / 1024:.0f} MiB | {c.get('target', 0) / 2**30:.1f} GiB |")
        out.append("")
    out.append("| tool | views | lines | " + " | ".join(SCENARIOS) + " | binary | run |")
    out.append("|---|---:|---:|" + "---:|" * len(SCENARIOS) + "---:|---|")
    for r in results:
        cells = [fmt_ms(r["times"].get(s)) for s in SCENARIOS]
        if r["errors"].get("app-cold"):
            cells[0] = "fails"
        b = f"{r['binary'] / 2**20:.0f} MiB" if r.get("binary") else ""
        views = f"{r['n']}" + (f" ({r['crates']} crates)" if r["crates"] else "")
        out.append(f"| {r['tool']} | {views} | {r['lines']} | " + " | ".join(cells) + f" | {b} | {r.get('run', '')} |")
    errors = [(r, s, e) for r in results for s, e in r["errors"].items()]
    if errors:
        out.append("")
        for r, s, e in errors:
            out.append(f"- {r['tool']} n={r['n']} {s}: `{e}`")
    return "\n".join(out) + "\n"


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--sizes", default="10,100,1000")
    ap.add_argument("--crates", type=int, default=0)
    ap.add_argument("--tools", default="cargo,zago")
    ap.add_argument("--reps", type=int, default=3)
    ap.add_argument("--profile", choices=["default", "lean"], default="default")
    ap.add_argument("--linker", choices=["lld", "mold"], default="lld")
    ap.add_argument("--cold", action="store_true")
    ap.add_argument("--run", action="store_true")
    ap.add_argument("--json")
    ap.add_argument("--markdown")
    a = ap.parse_args()
    sizes = [int(x) for x in a.sizes.split(",")]
    os.makedirs(WORK, exist_ok=True)
    results, cold = [], []
    log = sys.stderr
    for tool in a.tools.split(","):
        suffix = ("-lean" if a.profile == "lean" else "") + ("-mold" if a.linker == "mold" else "")
        target = os.path.join(WORK, f"{tool}-target{suffix}")
        if a.cold:
            shutil.rmtree(target, ignore_errors=True)
            app = os.path.join(WORK, f"{tool}-cold")
            gpui_gen.generate(sizes[0], app, a.crates)
            if a.profile == "lean":
                with open(os.path.join(app, "Cargo.toml"), "a") as f:
                    f.write(LEAN)
            dt, rss, code, out = measured(tool, app, env_for(tool, target, a.linker))
            c = {"tool": tool, "ms": dt, "rss": rss, "target": du(target)}
            if code != 0:
                c["error"] = first_error(out)
            print(f"== {tool} cold: {dt / 1000:.1f} s, {rss / 1024:.0f} MiB {c.get('error', '')}", file=log, flush=True)
            cold.append(c)
        for n in sizes:
            results.append(bench_app(tool, n, a, target, log))
    md = markdown(results, cold)
    print(md)
    if a.markdown:
        with open(a.markdown, "w") as f:
            f.write(md)
    if a.json:
        with open(a.json, "w") as f:
            json.dump({"cold": cold, "results": results, "profile": a.profile, "linker": a.linker}, f, indent=1)


if __name__ == "__main__":
    main()
