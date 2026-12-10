#!/usr/bin/env python3
"""Edit-and-rebuild scenarios on real crates: `zago build` (zustc) next to `cargo build` (rustc, incremental).

usage: python3 bench/scenarios.py [PROJECT ...] [--reps N] [--json PATH] [--markdown PATH]
       (from the repository root, after `cargo build --release -p zustc -p zago`; needs the network for `cargo fetch`)

The other benchmarks edit generated code (bench/gen*.py) or a few small crates. Here the code is a real crates.io
library, as if it were a member of your own workspace: each project is an app of cratebench/popular/apps/ with the
library it is about copied out of the registry next to it and used as a path dependency. Then, for each tool:

  cold          a build with no target directory
  no-op         the same build again
  body          an edit in the body of a plain function of the library
  generic       an edit in the body of a generic function the app instantiates
  add-fn        a new public function at the end of the library's root module
  comment       a comment line at the top of a library module (no code changes)
  sig           a new first parameter of a free function of the library, and its callers in the library passing it
                (a signature change and the bodies that follow it)
  field         a new field of a struct of the library, and the places that build the struct setting it (the type's
                layout changes)
  app           an edit in the app's main
  error         an edit that is a type error (`let _: u32 = "zust";` in the plain function of `body`): the time until
                the build fails with it
  fix           the error taken out again: the build after it
  check         `zago check` / `cargo check` after an edit of the plain function (what an editor runs on save)
  test          `zago test` / `cargo test` after an edit of the plain function, the app with a `#[test]` of its own
                (the build of the test program and its run)
  revert        the library and the app back as they were (what switching back to a branch does)

An edit inserts `let _ = core::hint::black_box(<n>u32);` at the start of the function, with a new n each repetition, so every
build sees a real change (sig and field put n in the argument and the field). Times are the median of --reps builds.
After each scenario both programs run, and their outputs must be the same ("same output"); after error, both builds
must have failed.

Nothing here is checked by CI: the table is for reading. bench/rustc_ratio.py turns some of it into floors.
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
APPS = os.path.join(ROOT, "cratebench/popular/apps")
ZAGO = os.environ.get("ZAGO") or os.path.join(os.environ.get("CARGO_TARGET_DIR") or os.path.join(ROOT, "target"), "release/zago")
WORK = os.path.join(ROOT, "out/scenarios")

# project -> (library, {scenario: (file in the library, the text that starts the function)})
# (a const fn cannot call black_box; the functions are ones the app's program reaches)
# (sig: a free function of the library, called by name only; field: the struct's file, the text after which the
# field goes, and the places that build the struct, each a text and what it becomes, {n} the repetition's number)
PROJECTS = {
    "base64": ("base64", {
        "body": ("src/engine/general_purpose/mod.rs", "fn encode_scalar_tail("),
        "generic": ("src/engine/mod.rs", "fn encode<T: AsRef<[u8]>>(&self, input: T) -> String {"),
        "comment": ("src/engine/mod.rs", None),
        "sig": "decode_chunk_4",
        "field": ("src/engine/general_purpose/mod.rs", "pub struct GeneralPurposeConfig {\n", [
            ("            // RFC states that padding must be applied by default\n",
             "            zust_bench: {n},\n            // RFC states that padding must be applied by default\n"),
        ]),
    }),
    "hashbrown": ("hashbrown", {
        "body": ("src/raw.rs", "fn capacity_to_buckets(cap: usize, table_layout: TableLayout)"),
        "generic": ("src/map.rs", "pub fn insert(&mut self, k: K, v: V) -> Option<V> {"),
        "comment": ("src/map.rs", None),
        "sig": "maximum_buckets_in",
        "field": ("src/raw.rs", "struct ProbeSeq {\n", [
            ("    fn probe_seq(&self, hash: u64) -> ProbeSeq {\n        ProbeSeq {\n",
             "    fn probe_seq(&self, hash: u64) -> ProbeSeq {\n        ProbeSeq {\n            zust_bench: {n},\n"),
        ]),
    }),
    "rand": ("rand", {
        "body": ("src/distr/bernoulli.rs", "pub fn new(p: f64) -> Result<Bernoulli, BernoulliError> {"),
        "generic": ("src/seq/slice.rs", "impl<T> SliceRandom for [T] {\n    fn shuffle<R>(&mut self, rng: &mut R)"),
        "comment": ("src/rng.rs", None),
        "sig": "calculate_bound_u32",
        "field": ("src/distr/bernoulli.rs", "pub struct Bernoulli {\n", [
            ("Bernoulli { p_int: ALWAYS_TRUE }", "Bernoulli { p_int: ALWAYS_TRUE, zust_bench: {n} }"),
            ("Ok(Bernoulli { p_int })", "Ok(Bernoulli { p_int, zust_bench: {n} })"),
            ("Ok(Bernoulli {\n", "Ok(Bernoulli {\n            zust_bench: {n},\n"),
        ]),
    }),
    "syn": ("syn", {
        "body": ("src/lit.rs", "pub(crate) fn parse_lit_str(s: &str) -> Option<(Box<str>, Box<str>)> {"),
        "generic": ("src/lib.rs", "pub fn parse_str<T: parse::Parse>(s: &str) -> Result<T> {"),
        "comment": ("src/expr.rs", None),
        "sig": "err_unexpected_token",
        "field": ("src/buffer.rs", "pub struct TokenBuffer {\n", [
            ("        Self {\n            entries: entries.into_boxed_slice(),\n",
             "        Self {\n            zust_bench: {n},\n            entries: entries.into_boxed_slice(),\n"),
        ]),
    }),
}
SCENARIOS = ["cold", "no-op", "body", "generic", "add-fn", "comment", "sig", "field", "app", "error", "fix", "check",
             "test", "revert"]
# (the app's test, put in its main.rs for the test scenario)
APP_TEST = "\n#[cfg(test)]\nmod zust_bench_tests {\n    #[test]\n    fn adds() {\n        assert_eq!(2 + 2, 4);\n    }\n}\n"


def sh(cmd, cwd, env=None, check=True):
    t = time.perf_counter()
    p = subprocess.run(cmd, cwd=cwd, capture_output=True, text=True, env=env)
    dt = (time.perf_counter() - t) * 1e3
    if check and p.returncode != 0:
        raise RuntimeError(f"{' '.join(cmd)} failed in {cwd}:\n{(p.stdout + p.stderr)[-3000:]}")
    return dt, p


def clean_env():
    """No compiler wrapper (CI's kache), no shared store: each tool on its own"""
    env = dict(os.environ)
    # (and the target directory in the app's directory, where both tools put it without CARGO_TARGET_DIR)
    for k in ("RUSTC_WRAPPER", "RUSTC_WORKSPACE_WRAPPER", "ZUST_STORE", "CARGO_BUILD_RUSTC_WRAPPER", "CARGO_TARGET_DIR",
              "CARGO_BUILD_TARGET_DIR"):
        env.pop(k, None)
    env.pop("CARGO_INCREMENTAL", None)  # cargo's default: incremental for path dependencies in the dev profile
    return env


def registry_dir(name, version):
    home = os.environ.get("CARGO_HOME") or os.path.expanduser("~/.cargo")
    src = os.path.join(home, "registry/src")
    for idx in sorted(os.listdir(src)):
        d = os.path.join(src, idx, f"{name}-{version}")
        if os.path.isdir(d):
            return d
    return None


def prepare(project, env):
    """WORK/<project>/app: the app; WORK/<project>/vendor/<library>: the library out of the registry, as a path
    dependency. The library sits outside the app's workspace, so that it is a path dependency, not a member: cargo
    does not resolve a non-member's dev-dependencies"""
    lib, _ = PROJECTS[project]
    src_app = os.path.join(APPS, project)
    m = re.search(rf'^{re.escape(lib)} = (?:\{{ version = )?"=([^"]+)"(.*)$', open(os.path.join(src_app, "Cargo.toml")).read(), re.M)
    version, rest = m.group(1), m.group(2)
    top = os.path.join(WORK, project)
    shutil.rmtree(top, ignore_errors=True)
    d = os.path.join(top, "app")
    shutil.copytree(src_app, d, ignore=shutil.ignore_patterns("target"))
    sh(["cargo", "fetch", "--locked"], d, env)
    src = registry_dir(lib, version)
    if not src:
        raise RuntimeError(f"{lib} {version} is not in the registry after cargo fetch")
    shutil.copytree(src, os.path.join(top, "vendor", lib), ignore=shutil.ignore_patterns("Cargo.toml.orig", ".cargo_vcs_info.json"))
    features = re.search(r"features = \[[^\]]*\]", rest)
    dep = f'{lib} = {{ path = "../vendor/{lib}"' + (f", {features.group(0)}" if features else "") + " }"
    toml = os.path.join(d, "Cargo.toml")
    text = re.sub(rf"^{re.escape(lib)} = .*$", dep, open(toml).read(), flags=re.M)
    open(toml, "w").write(text)
    # (the lock file changes only where the library now comes from)
    sh(["cargo", "update", "-p", lib, "--offline"], d, env)
    return d


def fn_start(text, anchor):
    """the index just after the `{` that opens the function `anchor` starts"""
    i = text.index(anchor)
    j = text.index("{\n", i + len(anchor) - 1)
    return j + 2


def first_plain_fn(text):
    """the first `fn` with a body that is neither const nor generic (for a project with no anchor for `body`)"""
    for m in re.finditer(r"^\s*(pub(\([^)]*\))? )?fn \w+\([^)]*\)[^{;]*\{\n", text, re.M):
        if "const" not in m.group(0) and "<" not in m.group(0).split("(")[0]:
            return m.end()
    raise RuntimeError("no plain fn")


class Edits:
    def __init__(self, d, project):
        self.d, self.project = d, project
        self.lib, self.spec = PROJECTS[project]
        self.saved = {}

    def path(self, rel):
        return os.path.join(os.path.dirname(self.d), "vendor", self.lib, rel)

    def keep(self, p):
        if p not in self.saved:
            self.saved[p] = open(p).read()
        return self.saved[p]

    def apply(self, scenario, n):
        if scenario in ("body", "generic"):
            rel, anchor = self.spec[scenario]
            p = self.path(rel)
            text = self.keep(p)
            at = fn_start(text, anchor) if anchor else first_plain_fn(text)
            open(p, "w").write(text[:at] + f"    let _ = core::hint::black_box({n}u32);\n" + text[at:])
        elif scenario == "add-fn":
            p = self.path("src/lib.rs")
            text = self.keep(p)
            open(p, "w").write(text + f"\n/// Added by bench/scenarios.py.\npub fn zust_scenario_added_{n}() -> u32 {{\n    {n}\n}}\n")
        elif scenario == "comment":
            rel, _ = self.spec["comment"]
            p = self.path(rel)
            text = self.keep(p)
            open(p, "w").write(f"// scenario edit {n}\n" + text)
        elif scenario == "app":
            p = os.path.join(self.d, "src/main.rs")
            text = self.keep(p)
            at = fn_start(text, "fn main() {")
            open(p, "w").write(text[:at] + f"    let _ = core::hint::black_box({n}u32);\n" + text[at:])
        elif scenario == "error":
            rel, anchor = self.spec["body"]
            p = self.path(rel)
            text = self.keep(p)
            at = fn_start(text, anchor) if anchor else first_plain_fn(text)
            open(p, "w").write(text[:at] + f"    let _: u32 = \"zust {n}\";\n" + text[at:])
        elif scenario == "sig":
            name = self.spec["sig"]
            found = 0
            for p in self.lib_files():
                text = self.keep(p)
                t = re.sub(rf"\bfn {name}\(", f"fn {name}(_zust_bench: u32, ", text)
                t = re.sub(rf"(?<!fn )(?<![\w.:]){name}\(", f"{name}({n}u32, ", t)
                found += t != text
                if t != text:
                    open(p, "w").write(t)
            if not found:
                raise RuntimeError(f"sig: no fn {name}")
        elif scenario == "field":
            rel, after, sites = self.spec["field"]
            p = self.path(rel)
            text = self.keep(p)
            if after not in text:
                raise RuntimeError(f"field: no {after!r} in {rel}")
            text = text.replace(after, after + "    zust_bench: u32,\n", 1)
            for old, new in sites:
                if old not in text:
                    raise RuntimeError(f"field: no {old!r} in {rel}")
                text = text.replace(old, new.replace("{n}", str(n)))
            open(p, "w").write(text)
        elif scenario == "app-test":
            p = os.path.join(self.d, "src/main.rs")
            open(p, "w").write(self.keep(p) + APP_TEST)

    def lib_files(self):
        root = self.path("src")
        return sorted(os.path.join(r, f) for r, _, fs in os.walk(root) for f in fs if f.endswith(".rs"))

    def revert(self):
        for p, text in self.saved.items():
            open(p, "w").write(text)


class Tool:
    def __init__(self, name, d, env):
        self.name, self.d, self.env = name, d, env
        bin_name = re.search(r'^name = "([^"]+)"', open(os.path.join(d, "Cargo.toml")).read(), re.M).group(1)
        prog = ["cargo"] if name == "cargo" else [ZAGO]
        self.build_cmd = prog + ["build", "--offline"] + (["-q"] if name == "cargo" else [])
        self.check_cmd = prog + ["check", "--offline"] + (["-q"] if name == "cargo" else [])
        self.test_cmd = prog + ["test", "--offline"] + (["-q"] if name == "cargo" else [])
        if name == "cargo":
            self.exe = os.path.join(d, "target/debug", bin_name)
            self.target = os.path.join(d, "target/debug")
        else:
            self.exe = os.path.join(d, "target/zust/debug", bin_name)
            self.target = os.path.join(d, "target/zust")

    def run(self, cmd, check=True):
        # (mtimes have a granularity: a change within it can look like no change)
        time.sleep(0.02)
        dt, p = sh(cmd, self.d, self.env, check=check)
        return dt, p

    def build(self):
        return self.run(self.build_cmd)[0]

    def failed_build(self):
        """the time of a build that must fail (an edit with a type error)"""
        dt, p = self.run(self.build_cmd, check=False)
        if p.returncode == 0:
            raise RuntimeError(f"{self.name}: the build with a type error succeeded")
        return dt

    def output(self):
        _, p = sh([self.exe], self.d, self.env, check=False)
        return p.returncode, p.stdout


def measure(project, reps, env):
    d = prepare(project, env)
    edits = Edits(d, project)
    tools = [Tool("zago", d, env), Tool("cargo", d, env)]
    rows = {t.name: {} for t in tools}
    same = {}
    for t in tools:
        shutil.rmtree(t.target, ignore_errors=True)
    for t in tools:
        rows[t.name]["cold"] = t.build()
        rows[t.name]["no-op"] = statistics.median(t.build() for _ in range(reps))
    n = 0
    for sc in ["body", "generic", "add-fn", "comment", "sig", "field", "app"]:
        times = {t.name: [] for t in tools}
        for _ in range(reps):
            n += 1
            edits.apply(sc, n)
            for t in tools:
                times[t.name].append(t.build())
        for t in tools:
            rows[t.name][sc] = statistics.median(times[t.name])
        outs = [t.output() for t in tools]
        same[sc] = outs[0] == outs[1]
        edits.revert()
        for t in tools:
            t.build()
    # (error, then fix: the type error in, the build fails; taken out, the build after it)
    times = {t.name: {"error": [], "fix": []} for t in tools}
    for _ in range(reps):
        n += 1
        edits.apply("error", n)
        for t in tools:
            times[t.name]["error"].append(t.failed_build())
        edits.revert()
        for t in tools:
            times[t.name]["fix"].append(t.build())
    for t in tools:
        for sc in ("error", "fix"):
            rows[t.name][sc] = statistics.median(times[t.name][sc])
    outs = [t.output() for t in tools]
    same["fix"] = outs[0] == outs[1]
    # (check: after one check of the unedited code, each an edit of the plain function, then `check`)
    for t in tools:
        t.run(t.check_cmd)
    times = {t.name: [] for t in tools}
    for _ in range(reps):
        n += 1
        edits.apply("body", n)
        for t in tools:
            times[t.name].append(t.run(t.check_cmd)[0])
    for t in tools:
        rows[t.name]["check"] = statistics.median(times[t.name])
    edits.revert()
    # (test: the app with a test of its own; after one `test`, each an edit of the plain function, then `test`, whose
    # output must say the test passed)
    edits.apply("app-test", 0)
    for t in tools:
        t.run(t.test_cmd)
    times = {t.name: [] for t in tools}
    for _ in range(reps):
        n += 1
        edits.apply("body", n)
        for t in tools:
            dt, p = t.run(t.test_cmd)
            if "zust_bench_tests::adds" not in p.stdout + p.stderr and "1 passed" not in p.stdout + p.stderr:
                raise RuntimeError(f"{t.name} test: the app's test did not run:\n{(p.stdout + p.stderr)[-1500:]}")
            times[t.name].append(dt)
    for t in tools:
        rows[t.name]["test"] = statistics.median(times[t.name])
    edits.revert()
    for t in tools:
        t.build()
    # (revert: from an edited state back to the original, timed)
    edits.apply("body", n + 1)
    edits.apply("app", n + 1)
    for t in tools:
        t.build()
    edits.revert()
    for t in tools:
        rows[t.name]["revert"] = t.build()
    outs = [t.output() for t in tools]
    same["revert"] = outs[0] == outs[1]
    lines = sum(open(os.path.join(r, f)).read().count("\n") for r, _, fs in os.walk(os.path.join(os.path.dirname(d), "vendor", PROJECTS[project][0], "src")) for f in fs if f.endswith(".rs"))
    return {"project": project, "library_lines": lines, "times": rows, "same_output": same}


def markdown(results, header):
    out = [header, ""]
    out.append("| project | tool | " + " | ".join(SCENARIOS) + " | same output |")
    out.append("|---|---|" + "---:|" * len(SCENARIOS) + "---|")
    for r in results:
        if "error" in r:
            out.append(f"| {r['project']} | - | " + " | ".join("" for _ in SCENARIOS) + f" | error: {r['error']} |")
            continue
        for tool in ("zago", "cargo"):
            cells = [f"{r['times'][tool][s]:.0f}" for s in SCENARIOS]
            same = "" if tool == "cargo" else ("yes" if all(r["same_output"].values()) else "no: " + ", ".join(k for k, v in r["same_output"].items() if not v))
            label = f"{r['project']} ({r['library_lines'] // 1000}k lines)" if tool == "zago" else ""
            out.append(f"| {label} | {tool} | " + " | ".join(cells) + f" | {same} |")
        ratio = [f"{r['times']['cargo'][s] / max(r['times']['zago'][s], 0.1):.1f}x" for s in SCENARIOS]
        out.append("| | cargo / zago | " + " | ".join(ratio) + " | |")
    return "\n".join(out) + "\n"


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("projects", nargs="*")
    ap.add_argument("--reps", type=int, default=3)
    ap.add_argument("--json")
    ap.add_argument("--markdown")
    a = ap.parse_args()
    env = clean_env()
    projects = a.projects or list(PROJECTS)
    results = []
    for p in projects:
        try:
            results.append(measure(p, a.reps, env))
        except Exception as e:  # (one project's failure does not hide the others)
            msg = str(e).strip().splitlines()
            results.append({"project": p, "error": (msg[-1] if msg else repr(e))[:200]})
            print(f"{p}: {e}", file=sys.stderr)
    rustc = subprocess.run(["rustc", "--version"], capture_output=True, text=True).stdout.strip()
    md = markdown(results, f"Times in ms (median of {a.reps}); {rustc}; cargo's dev profile (incremental), zago without -O.")
    print(md)
    if a.markdown:
        open(a.markdown, "w").write(md)
    if a.json:
        json.dump({"rustc": rustc, "reps": a.reps, "results": results}, open(a.json, "w"), indent=1)


if __name__ == "__main__":
    main()
