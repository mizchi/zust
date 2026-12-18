#!/usr/bin/env python3
"""Build costs of application-shaped programs over popular crates: derives (serde, thiserror), async (tokio::sync,
futures), a service that puts them together with regex, chrono, tracing and indexmap, and that service again as a
workspace (its model and store in a library, a derive of its own in a proc-macro crate, the app at the root).

usage: python3 bench/realworld.py [APP ...] [--reps N] [--no-valgrind] [--tools cargo,blaze,forge] [--no-cargo]
                                  [--json PATH] [--markdown PATH] [--rustc]
       (from the repository root, after `cargo build --release -p zustc -p zago`; needs the network for `cargo fetch`
        the first time)

The other benchmarks build generated code (bench/gen*.py) or a few crates with no dependencies of their own, and so
reach little of what real programs make zustc do: proc-macro expansion, the code serde's and thiserror's derives
generate, async lowering, dozens of crates in one build. Each cratebench/realworld/apps/<app>/ is such a program
(Cargo.lock pins every crate). For each app, in a fixed work directory (~/.cache/zust-realworld, or
$ZUST_REALWORLD_WORK, so that paths, which go into the build, do not move the counts):

  cold       `zago build` with no target directory: every crate, and rustc builds the proc-macro crates (time only)
  run        the program's stdout against expected.txt (what rustc's build prints): pass | mismatch | crash | timeout
  no-op      the same build again
  edit-app   a line added at the start of `fn main` (an edit in the app's own code)
  edit-type  a doc comment added to a type with derives (a derive's input changes; for the proc-macro derives,
             their expansion has to be redone)
  (zago and cargo only, not counted under valgrind:)
  edit-field a new field (or variant) of that type, and the places that build it setting it: the type changes
  error      a type error in `fn main` (`let _: u32 = "zust";`): the time until the build fails with it
  fix        the error taken out again: the build after it
  check      `zago check` / `cargo check` after an edit-app edit (what an editor runs on save)
  test       `zago test` / `cargo test` after an edit-app edit, the app with a `#[test]` of its own (the test program's
             build and its run)
  (the development loop's other edits, where an app has what they edit; zago and cargo only:)
  edit-mod   a line added at the start of a fn outside src/main.rs (MOD_EDIT: another module, or another crate of the
             workspace)
  error-mod  a type error in that fn: the time until the build fails with it; fix-mod: the build after it is taken out
  check-mod  check after an edit-mod edit; check-field: check after an edit-field edit
  check-build  check after a build of the same sources (edit-app, built, then checked: the editor's check after a
             build in a terminal)
  rename     a public fn renamed, and its calls in another file (RENAME_EDIT)
  derive-add `#[derive(Hash)]` added to a type (DERIVE_EDIT)
  feature-on a feature of a dependency turned on in a manifest (FEATURE_EDIT); feature-off: turned off again. Both
             manifests are built once first, so that each is a configuration built before
  build-after-test / test-after-build  build and test one after the other, with a dev-dependency that turns on a
             feature of a crate the app uses (DEV_FEATURE): the test build's crates are built with it, the build's
             without
  edit-pm    a line added to the body of a proc-macro of the app's own workspace (PM_EDIT)
  build-lib  an edit-mod edit in the workspace's library, built alone (`--manifest-path <lib>/Cargo.toml`, as `-p`);
             build-all: the build of the app after it

Each scenario is timed (the median of --reps builds) and, with valgrind, its instructions are counted (cachegrind,
-j 1, every process the build starts: zago with zustc's work in it, the toolchain's proc-macro server, the linker),
split by process. The counts are taken in builds under valgrind only, after one that is not counted: zustc keys its
caches by the compiler's identity, which under valgrind is valgrind's, so a build under valgrind after a native one
compiles every crate again. Instruction counts move by well under 1% from run to run; times move by 10-30% on a shared
machine. The phases (ZUSTC_PROF and `zago --time`) of an edit-app build show where its time goes.

The same scenarios are then timed with other build tools, each in WORK/<app>-<tool>, for comparison (--tools, default
cargo and those of blaze and forge that are installed; --no-cargo leaves cargo out):

  cargo  `cargo build`: rustc's debug profile, incremental
  blaze  `blaze build` (indexable-inc/blaze, a cargo replacement whose daemon keeps the workspace compiled; `blaze stop`
         before the cold build, then the daemon stays up as it is meant to). $BLAZE or the PATH
  forge  `forge build` (0xtlt/forge: cargo with rustc's front end and forge's code generator instead of LLVM, debug
         profile), with a store of compiled crates of its own (FORGE_STORE=WORK/<app>-forge-store), empty before the
         cold build. $FORGE, the PATH or ~/.forge/bin

For each tool: the cold build, the program's output against expected.txt, and the median time of each scenario.

--rustc builds each app with cargo (rustc) and checks that it prints expected.txt (or writes expected.txt when there is
none). Nothing here is checked by CI yet.
"""
import argparse
import json
import os
import re
import shutil
import statistics
import subprocess
import sys
import tempfile
import time

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
sys.path.insert(0, os.path.join(ROOT, "bench"))
from ci_bench import VG_ENV  # noqa: E402

APPS_DIR = os.path.join(ROOT, "cratebench/realworld/apps")
ZAGO = os.environ.get("ZAGO") or os.path.join(os.environ.get("CARGO_TARGET_DIR") or os.path.join(ROOT, "target"), "release/zago")
WORK = os.environ.get("ZUST_REALWORLD_WORK") or os.path.expanduser("~/.cache/zust-realworld")
RUN_TIMEOUT = 60
# The build tools compared with zago: the command (its program first, from $<NAME> or the PATH), what runs before a cold
# build, and where the program is. Each builds a copy of the app in WORK/<app>-<tool>
TOOLS = {
    "cargo": {"cmd": ["build", "--locked", "--offline", "-q"], "exe": "target/debug"},
    "blaze": {"cmd": ["build", "-q"], "exe": "target/debug", "before_cold": ["stop"]},
    # (with a store of its own, WORK/<app>-forge-store, empty before the cold build: ~/.forge/store is shared by every
    # project, so the second app to build a crate would find it there)
    "forge": {"cmd": ["build", "--locked", "--offline", "-q"], "exe": "target/debug", "store": "FORGE_STORE",
              "version": ["--forge-version"]},
}


def tool_bin(tool):
    """the tool's program, or None when it is not installed"""
    found = os.environ.get(tool.upper()) or shutil.which(tool)
    if not found and tool == "forge":
        found = shutil.which("forge", path=os.path.expanduser("~/.forge/bin"))
    return found



# app -> the type edit-type documents: (file, the text its line starts with)
TYPE_EDIT = {
    "derive": ("src/main.rs", "pub struct Money {"),
    "errors": ("src/main.rs", "pub enum ConfigError {"),
    "async": ("src/main.rs", "enum Job {"),
    "service": ("src/model.rs", "pub struct Task {"),
    "workspace": ("core/src/model.rs", "pub struct Task {"),
}
SCENARIOS = ["no-op", "edit-app", "edit-type"]
# app -> edit-field's edit: (file, the text after which the new member goes, the member ({n}: the repetition's
# number), and the places that build the type: (file, text, what it becomes)). A field is skipped by serde, so that the
# program's output stays as it was
FIELD_EDIT = {
    "derive": ("src/main.rs", "pub struct Money {\n", "    #[serde(skip)]\n    pub zust_bench_{n}: u32,\n", []),
    "errors": ("src/main.rs", "pub enum ConfigError {\n", "    #[error(\"zust bench {n}\")]\n    ZustBench{n},\n", []),
    "async": ("src/main.rs", "struct Done {\n", "    zust_bench_{n}: u32,\n",
              [("src/main.rs", "Done { worker: id, job: name, value }", "Done { worker: id, job: name, value, zust_bench_{n}: 0 }")]),
    "service": ("src/model.rs", "pub struct Task {\n", "    #[serde(skip)]\n    pub zust_bench_{n}: u32,\n",
                [("src/store.rs", "        let task = Task {\n", "        let task = Task {\n            zust_bench_{n}: 0,\n")]),
    "workspace": ("core/src/model.rs", "pub struct Task {\n", "    #[serde(skip)]\n    pub zust_bench_{n}: u32,\n",
                  [("core/src/store.rs", "        let task = Task {\n", "        let task = Task {\n            zust_bench_{n}: 0,\n")]),
}
# app -> a fn outside src/main.rs (in another module, or in another crate of the workspace) that edit-mod, error-mod and
# check-mod edit the body of: (file, the text its header starts with). Apps of one file have none
MOD_EDIT = {
    "service": ("src/store.rs", "fn allowed("),
    "workspace": ("core/src/store.rs", "fn allowed("),
}
# app -> rename's edit: a public fn renamed ({n}: the repetition's number) in its file and in the file that calls it:
# [(file, text, what it becomes)]
RENAME_EDIT = {
    "service": [("src/router.rs", "pub fn parse(line: &str)", "pub fn parse_{n}(line: &str)"),
                ("src/main.rs", "router::parse(line)", "router::parse_{n}(line)")],
    "workspace": [("core/src/error.rs", "pub fn status(&self)", "pub fn status_{n}(&self)"),
                  ("src/main.rs", "e.status()", "e.status_{n}()")],
}
# app -> derive-add's edit: `#[derive(Hash)]` added to a type that has none: (file, the text its line starts with)
DERIVE_EDIT = {
    "derive": ("src/main.rs", "pub enum Currency {"),
    "service": ("src/model.rs", "pub enum Priority {"),
    "workspace": ("core/src/model.rs", "pub enum Priority {"),
}
# app -> feature-on's edit: a feature of a dependency turned on in a manifest, one that brings no crate with it (and so
# leaves Cargo.lock as it is): (file, text, what it becomes)
SERDE_RC = ('serde = { version = "=1.0.229", features = ["derive"] }', 'serde = { version = "=1.0.229", features = ["derive", "rc"] }')
FEATURE_EDIT = {"derive": ("Cargo.toml", *SERDE_RC), "service": ("Cargo.toml", *SERDE_RC), "workspace": ("core/Cargo.toml", *SERDE_RC)}
# app -> what build-after-test and test-after-build add at the end of the app's manifest: a dev-dependency that turns on
# a feature of a crate the app depends on already, in the test build only (resolver 2), as dev-dependencies often do:
# then a build and a test build that follow each other build that crate (and the crates over it) differently
DEV_FEATURE = '\n[dev-dependencies]\nserde_json = { version = "=1.0.154", features = ["raw_value"] }\n'
DEV_FEATURE_APPS = ["derive", "service", "workspace"]
# app -> edit-pm's edit: the body of a proc-macro of the app's own (a crate of its workspace): (file, the fn's header)
PM_EDIT = {"workspace": ("derive/src/lib.rs", "pub fn describe(input: TokenStream) -> TokenStream {")}
# app -> the library of its workspace that build-lib builds alone (`--manifest-path <it>/Cargo.toml`)
LIB_MEMBER = {"workspace": "core"}
# (zago's and cargo's only: the other tools' commands for them differ)
DEV_SCENARIOS = ["edit-field", "error", "fix", "check", "test", "edit-mod", "error-mod", "fix-mod", "check-mod",
                 "check-field", "check-build", "rename", "derive-add", "feature-on", "feature-off", "build-after-test",
                 "test-after-build", "edit-pm", "build-lib", "build-all"]
APP_TEST = "\n#[cfg(test)]\nmod zust_bench_tests {\n    #[test]\n    fn adds() {\n        assert_eq!(2 + 2, 4);\n    }\n}\n"


def clean_env(extra=None):
    """No compiler wrapper, no shared store: zago on its own"""
    env = dict(os.environ)
    # (and the target directory in the app's directory, where zago puts it without CARGO_TARGET_DIR)
    for k in ("RUSTC_WRAPPER", "RUSTC_WORKSPACE_WRAPPER", "ZUST_STORE", "CARGO_BUILD_RUSTC_WRAPPER", "CARGO_TARGET_DIR",
              "CARGO_BUILD_TARGET_DIR"):
        env.pop(k, None)
    # (cargo's default, incremental in the dev profile: CI's rust-cache exports CARGO_INCREMENTAL=0, which would time
    # cargo's edit builds without its incremental cache)
    env.pop("CARGO_INCREMENTAL", None)
    env.update(extra or {})
    return env


def sh(cmd, cwd, env=None, check=True, timeout=None):
    t = time.perf_counter()
    p = subprocess.run(cmd, cwd=cwd, capture_output=True, text=True, env=env or clean_env(), timeout=timeout)
    dt = (time.perf_counter() - t) * 1e3
    if check and p.returncode != 0:
        raise RuntimeError(f"{' '.join(cmd)} failed in {cwd}:\n{(p.stdout + p.stderr)[-3000:]}")
    return dt, p


def process_kind(command):
    """What a process of the build is, by its program's name"""
    prog = os.path.basename(command.split()[0]) if command else "?"
    if prog == "zago":
        return "zago"
    if "proc-macro-srv" in prog:
        return "proc-macro"
    if prog in ("cc", "gcc", "clang", "ld", "ld.lld", "ld.bfd", "ld.gold", "mold", "wild", "rust-lld", "collect2") or prog.startswith("ld"):
        return "link"
    if prog in ("rustc", "rustc-real"):
        return "rustc"
    return prog


def instructions(cmd, cwd):
    """The instructions (millions) of a command and of every program it starts, by kind of process (cachegrind, no
    cache simulation). Each process writes its own log (--log-file): zago starts the proc-macro server with its stderr
    on /dev/null, where valgrind's report would go otherwise. Forked children are left out: valgrind gives each the
    count of its parent's work before the fork too (the builds here run with -j 1, which forks none)"""
    logs = tempfile.mkdtemp(prefix="realworld-vg-")
    try:
        p = subprocess.run(["valgrind", "--tool=cachegrind", "--cache-sim=no", "--trace-children=yes",
                            "--cachegrind-out-file=/dev/null", f"--log-file={logs}/%p", *cmd],
                           capture_output=True, text=True, cwd=cwd, env=clean_env(VG_ENV))
        if p.returncode != 0:
            raise RuntimeError(f"{' '.join(cmd)} exited with {p.returncode} under valgrind: {p.stderr[-800:]}")
        # (the proc-macro server ends when zago closes its stdin, so it can still be writing its report)
        deadline = time.time() + 30
        while True:
            texts = [open(os.path.join(logs, f)).read() for f in os.listdir(logs)]
            if all("I refs:" in t or "Command:" not in t for t in texts) or time.time() > deadline:
                break
            time.sleep(0.2)
    finally:
        shutil.rmtree(logs, ignore_errors=True)
    by = {}
    for t in texts:
        cmd_m = re.search(r"^==\d+== Command: (.*)$", t, re.M)
        refs_m = re.search(r"^==\d+== I\s+refs:\s+([\d,]+)", t, re.M)
        if cmd_m and refs_m:
            k = process_kind(cmd_m.group(1))
            by[k] = by.get(k, 0.0) + int(refs_m.group(1).replace(",", "")) / 1e6
    if not by:
        raise RuntimeError(f"no cachegrind counts for {' '.join(cmd)}")
    return sum(by.values()), by


class Edits:
    def __init__(self, d, app):
        self.d, self.app = d, app
        self.saved = {}

    def keep(self, p):
        if p not in self.saved:
            self.saved[p] = open(p).read()
        return self.saved[p]

    def apply(self, scenario, n, on_top=False):
        """The scenario's edit, on the file as it was first (on_top: as it is now, after the edits before it)"""
        def base(p):
            text = self.keep(p)
            return open(p).read() if on_top else text
        if scenario == "edit-app":
            p = os.path.join(self.d, "src/main.rs")
            text = base(p)
            m = re.search(r"^fn main\(\)[^{]*\{\n", text, re.M)
            open(p, "w").write(text[:m.end()] + f"    let _ = std::hint::black_box({n}u32);\n" + text[m.end():])
        elif scenario == "edit-type":
            rel, anchor = TYPE_EDIT[self.app]
            p = os.path.join(self.d, rel)
            text = base(p)
            at = text.index("\n" + anchor) + 1
            open(p, "w").write(text[:at] + f"/// (edited by bench/realworld.py: {n})\n" + text[at:])
        elif scenario == "edit-field":
            rel, after, member, sites = FIELD_EDIT[self.app]
            texts = {}
            for f in [rel] + [x[0] for x in sites]:
                p = os.path.join(self.d, f)
                texts[p] = texts.get(p) or base(p)
            p = os.path.join(self.d, rel)
            if after not in texts[p]:
                raise RuntimeError(f"edit-field: no {after!r} in {rel}")
            texts[p] = texts[p].replace(after, after + member.replace("{n}", str(n)), 1)
            for f, old, new in sites:
                p = os.path.join(self.d, f)
                if old not in texts[p]:
                    raise RuntimeError(f"edit-field: no {old!r} in {f}")
                texts[p] = texts[p].replace(old, new.replace("{n}", str(n)))
            for p, t in texts.items():
                open(p, "w").write(t)
        elif scenario == "error":
            p = os.path.join(self.d, "src/main.rs")
            text = base(p)
            m = re.search(r"^fn main\(\)[^{]*\{\n", text, re.M)
            open(p, "w").write(text[:m.end()] + f"    let _: u32 = \"zust {n}\";\n" + text[m.end():])
        elif scenario == "app-test":
            p = os.path.join(self.d, "src/main.rs")
            # (read before the file is opened for writing, which empties it: the first edit keeps the text it reads)
            text = base(p)
            open(p, "w").write(text + APP_TEST)
        elif scenario in ("edit-mod", "error-mod", "edit-pm"):
            rel, head = PM_EDIT[self.app] if scenario == "edit-pm" else MOD_EDIT[self.app]
            line = f"    let _: u32 = \"zust {n}\";\n" if scenario == "error-mod" else f"    let _ = std::hint::black_box({n}u32);\n"
            p = os.path.join(self.d, rel)
            text = base(p)
            at = text.index("{\n", text.index(head)) + 2
            open(p, "w").write(text[:at] + line + text[at:])
        elif scenario == "rename":
            texts = {}
            for rel, old, new in RENAME_EDIT[self.app]:
                p = os.path.join(self.d, rel)
                texts[p] = texts.get(p) or base(p)
                if old not in texts[p]:
                    raise RuntimeError(f"rename: no {old!r} in {rel}")
                texts[p] = texts[p].replace(old, new.replace("{n}", str(n)))
            for p, t in texts.items():
                open(p, "w").write(t)
        elif scenario == "derive-add":
            rel, anchor = DERIVE_EDIT[self.app]
            p = os.path.join(self.d, rel)
            text = base(p)
            at = text.index("\n" + anchor) + 1
            open(p, "w").write(text[:at] + f"#[derive(Hash)]\n/// (derive added by bench/realworld.py: {n})\n" + text[at:])
        elif scenario == "feature-on":
            rel, old, new = FEATURE_EDIT[self.app]
            p = os.path.join(self.d, rel)
            text = base(p)
            if old not in text:
                raise RuntimeError(f"feature-on: no {old!r} in {rel}")
            open(p, "w").write(text.replace(old, new, 1))
        elif scenario == "dev-feature":
            p = os.path.join(self.d, "Cargo.toml")
            text = base(p)
            open(p, "w").write(text + DEV_FEATURE)

    def revert(self):
        # (only the files that differ: rewriting one as it was would still move its mtime, which cargo takes for a
        #  change of the crate's sources)
        for p, text in self.saved.items():
            if open(p).read() != text:
                open(p, "w").write(text)


def prepare(app):
    """WORK/<app>: the app, its crates fetched, no target directory"""
    d = os.path.join(WORK, app)
    shutil.rmtree(d, ignore_errors=True)
    shutil.copytree(os.path.join(APPS_DIR, app), d, ignore=shutil.ignore_patterns("target", "expected.txt"))
    sh(["cargo", "fetch", "--locked"], d)
    return d


def build_cmd(jobs=None):
    return [ZAGO, "build", "--offline"] + (["-j", str(jobs)] if jobs else [])


def build(d, extra_env=None, args=()):
    # (mtimes have a granularity: a change within it can look like no change)
    time.sleep(0.02)
    return sh(build_cmd() + list(args), d, clean_env(extra_env))


def exe_of(d, under="target/zust/debug"):
    name = re.search(r'^name = "([^"]+)"', open(os.path.join(d, "Cargo.toml")).read(), re.M).group(1)
    return os.path.join(d, under, name)


def run_status(d, app, exe=None):
    want = open(os.path.join(APPS_DIR, app, "expected.txt")).read()
    try:
        p = subprocess.run([exe or exe_of(d)], cwd=d, capture_output=True, text=True, timeout=RUN_TIMEOUT)
    except subprocess.TimeoutExpired:
        return "timeout"
    if p.returncode != 0:
        return f"crash ({p.returncode})"
    return "pass" if p.stdout == want else "mismatch"


PROF = re.compile(r"^\s+(\(?[\w-]+\)?)\s+([\d.]+) ms\b(.*)$")
LINK = re.compile(r"^\s+link \S+\s+([\d.]+) ms\b")


def phases(d, app, n):
    """Where an edit-app build's time goes: zustc's stages (ZUSTC_PROF) and zago's (--time), in ms"""
    e = Edits(d, app)
    e.apply("edit-app", n)
    _, p = build(d, {"ZUSTC_PROF": "1"}, ["--time"])
    e.revert()
    build(d)
    out = {}
    for line in p.stderr.splitlines():
        m = LINK.match(line)
        if m:
            out["link"] = out.get("link", 0.0) + float(m.group(1))
            continue
        m = PROF.match(line)
        if m and m.group(1) not in ("total",):
            # (the app's own crate, by one name for every app: zustc's work on it, the stages above included)
            k = "app crate" if m.group(1) == f"realworld-{app}" else m.group(1)
            out[k] = out.get(k, 0.0) + float(m.group(2))
    return out


def lines_of(d):
    """the app's own lines of Rust: its src/, and its workspace's other crates' (target/ left out)"""
    n = 0
    for r, ds, fs in os.walk(d):
        ds[:] = [x for x in ds if not (r == d and x == "target")]
        n += sum(open(os.path.join(r, f)).read().count("\n") for f in fs if f.endswith(".rs"))
    return n


def dev_scenarios(d, app, reps, prog, args, env):
    """DEV_SCENARIOS with one tool: prog its program, args what follows the subcommand. A scenario that fails is left
    out of the times and named in "_failed" (with its error), so that the others still count"""
    def run(sub, check=True, extra=()):
        # (mtimes have a granularity: a change within it can look like no change)
        time.sleep(0.02)
        return sh([prog, sub, *args, *extra], d, env, check=check)
    edits = Edits(d, app)
    out, failed = {}, {}
    n = [1000]

    def edit_field():
        times = []
        for _ in range(reps):
            n[0] += 1
            edits.apply("edit-field", n[0])
            times.append(run("build")[0])
        edits.revert()
        run("build")
        return {"edit-field": statistics.median(times)}

    def error_fix():
        times = {"error": [], "fix": []}
        for _ in range(reps):
            n[0] += 1
            edits.apply("error", n[0])
            dt, p = run("build", check=False)
            if p.returncode == 0:
                raise RuntimeError(f"{prog}: the build with a type error succeeded")
            times["error"].append(dt)
            edits.revert()
            times["fix"].append(run("build")[0])
        return {"error": statistics.median(times["error"]), "fix": statistics.median(times["fix"])}

    def check():
        run("check")
        times = []
        for _ in range(reps):
            n[0] += 1
            edits.apply("edit-app", n[0])
            times.append(run("check")[0])
        edits.revert()
        return {"check": statistics.median(times)}

    def ran_test(p):
        if "1 passed" not in p.stdout + p.stderr and "zust_bench_tests::adds" not in p.stdout + p.stderr:
            raise RuntimeError(f"{prog} test: the app's test did not run:\n{(p.stdout + p.stderr)[-1500:]}")

    def test():
        edits.apply("app-test", 0)
        run("test")
        times = []
        for _ in range(reps):
            n[0] += 1
            edits.apply("app-test", 0)
            edits.apply("edit-app", n[0], on_top=True)
            dt, p = run("test")
            ran_test(p)
            times.append(dt)
        edits.revert()
        run("build")
        return {"test": statistics.median(times)}

    def edit_then(scenario, sub="build"):
        """an edit, timed with sub, undone and built again (untimed) each time"""
        times = []
        for _ in range(reps):
            n[0] += 1
            edits.apply(scenario, n[0])
            times.append(run(sub)[0])
            edits.revert()
            run("build")
        return times

    def edit_mod():
        return {"edit-mod": statistics.median(edit_then("edit-mod"))}

    def error_fix_mod():
        times = {"error-mod": [], "fix-mod": []}
        for _ in range(reps):
            n[0] += 1
            edits.apply("error-mod", n[0])
            dt, p = run("build", check=False)
            if p.returncode == 0:
                raise RuntimeError(f"{prog}: the build with a type error in {MOD_EDIT[app][0]} succeeded")
            times["error-mod"].append(dt)
            edits.revert()
            times["fix-mod"].append(run("build")[0])
        return {k: statistics.median(v) for k, v in times.items()}

    def check_after(name, scenario):
        def f():
            run("check")
            times = []
            for _ in range(reps):
                n[0] += 1
                edits.apply(scenario, n[0])
                times.append(run("check")[0])
            edits.revert()
            run("build")
            return {name: statistics.median(times)}
        return f

    def check_build():
        # (the check of the sources a build has just built, as an editor's check after a build in a terminal)
        times = []
        for _ in range(reps):
            n[0] += 1
            edits.apply("edit-app", n[0])
            run("build")
            times.append(run("check")[0])
        edits.revert()
        run("build")
        return {"check-build": statistics.median(times)}

    def simple(name):
        return lambda: {name: statistics.median(edit_then(name))}

    def feature():
        # (each of the two manifests built once first: the times are those of going back to a configuration built
        #  before, as a feature turned on and off again is)
        times = {"feature-on": [], "feature-off": []}
        edits.apply("feature-on", 0)
        run("build")
        edits.revert()
        run("build")
        for _ in range(reps):
            edits.apply("feature-on", 0)
            times["feature-on"].append(run("build")[0])
            edits.revert()
            times["feature-off"].append(run("build")[0])
        return {k: statistics.median(v) for k, v in times.items()}

    def dev_feature():
        times = {"build-after-test": [], "test-after-build": []}
        edits.apply("dev-feature", 0)
        edits.apply("app-test", 0, on_top=True)
        run("test")
        run("build")
        for _ in range(reps):
            dt, p = run("test")
            ran_test(p)
            times["test-after-build"].append(dt)
            times["build-after-test"].append(run("build")[0])
        edits.revert()
        run("build")
        return {k: statistics.median(v) for k, v in times.items()}

    def build_lib():
        # (an edit of the library, built alone (`--manifest-path`, as `-p` would) and then with the app)
        lib = ["--manifest-path", os.path.join(d, LIB_MEMBER[app], "Cargo.toml")]
        times = {"build-lib": [], "build-all": []}
        for _ in range(reps):
            n[0] += 1
            edits.apply("edit-mod", n[0])
            times["build-lib"].append(run("build", extra=lib)[0])
            times["build-all"].append(run("build")[0])
            edits.revert()
            run("build")
        return {k: statistics.median(v) for k, v in times.items()}

    run("build")
    groups = [(["edit-field"], edit_field), (["error", "fix"], error_fix), (["check"], check), (["test"], test)]
    if app in MOD_EDIT:
        groups += [(["edit-mod"], edit_mod), (["error-mod", "fix-mod"], error_fix_mod),
                   (["check-mod"], check_after("check-mod", "edit-mod"))]
    groups += [(["check-field"], check_after("check-field", "edit-field")), (["check-build"], check_build)]
    if app in RENAME_EDIT:
        groups.append((["rename"], simple("rename")))
    if app in DERIVE_EDIT:
        groups.append((["derive-add"], simple("derive-add")))
    if app in FEATURE_EDIT:
        groups.append((["feature-on", "feature-off"], feature))
    if app in DEV_FEATURE_APPS:
        groups.append((["build-after-test", "test-after-build"], dev_feature))
    if app in PM_EDIT:
        groups.append((["edit-pm"], simple("edit-pm")))
    if app in LIB_MEMBER:
        groups.append((["build-lib", "build-all"], build_lib))
    for names, f in groups:
        try:
            out.update(f())
        except Exception as e:
            edits.revert()
            msg = [l for l in str(e).strip().splitlines() if l.strip()]
            for name in names:
                failed[name] = (next((l for l in msg if l.startswith("error")), msg[-1] if msg else repr(e)))[:200]
            print(f"{app}: {prog} {'/'.join(names)}: {e}", file=sys.stderr)
            run("build", check=False)
    if failed:
        out["_failed"] = failed
    return out


def measure(app, reps, vg):
    d = prepare(app)
    r = {"app": app, "lines": lines_of(d), "times": {}, "instructions": {}, "by_process": {}}
    dt, _ = build(d)
    r["cold_ms"] = dt
    _, p = build(d, args=["--time"])
    r["crates"] = sum(1 for line in p.stderr.splitlines() if re.match(r"^\s+\S+\s+fresh$", line))
    r["run"] = run_status(d, app)
    edits = Edits(d, app)
    n = 0
    for sc in SCENARIOS:
        times = []
        for _ in range(reps):
            n += 1
            if sc != "no-op":
                edits.apply(sc, n)
            times.append(build(d)[0])
            if sc != "no-op":
                edits.revert()
                build(d)
        r["times"][sc] = statistics.median(times)
    dev = dev_scenarios(d, app, reps, ZAGO, ["--offline"], clean_env())
    if "_failed" in dev:
        r["failed"] = dev.pop("_failed")
    r["times"].update(dev)
    r["phases"] = phases(d, app, n + 1)
    if vg:
        t = time.perf_counter()
        r["instructions"], r["by_process"] = counts(d, app, n + 2)
        r["valgrind_s"] = time.perf_counter() - t
    return r


def counts(d, app, n):
    """The instructions of each scenario, in builds under valgrind only. zustc keys its caches by the compiler's
    identity, the stat of /proc/self/exe, which under valgrind is valgrind's: a build under valgrind after a native one
    compiles every crate's functions again (and a native one after it too). So one build under valgrind comes first
    and is not counted. edit-type is made on top of edit-app (a build to undo edit-app would cost as much as it)"""
    total, by = {}, {}
    instructions(build_cmd(1), d)
    # (the least of 3, as the KPIs take it)
    total["no-op"], by["no-op"] = min((instructions(build_cmd(1), d) for _ in range(3)), key=lambda c: c[0])
    edits = Edits(d, app)
    for sc in ("edit-app", "edit-type"):
        edits.apply(sc, n, on_top=True)
        time.sleep(0.02)
        total[sc], by[sc] = instructions(build_cmd(1), d)
    edits.revert()
    return total, by


def measure_tool(app, reps, tool):
    """The same scenarios with another build tool (TOOLS), for comparison: the cold build, the program's output, and
    the times"""
    spec = TOOLS[tool]
    prog = tool_bin(tool)
    d = os.path.join(WORK, f"{app}-{tool}")
    shutil.rmtree(d, ignore_errors=True)
    shutil.copytree(os.path.join(APPS_DIR, app), d, ignore=shutil.ignore_patterns("target", "expected.txt"))
    env = clean_env()
    if spec.get("store"):
        env[spec["store"]] = d + "-store"
        shutil.rmtree(d + "-store", ignore_errors=True)
    if spec.get("before_cold"):
        sh([prog, *spec["before_cold"]], d, env, check=False)

    def one():
        time.sleep(0.02)
        dt, _ = sh([prog, *spec["cmd"]], d, env)
        return dt

    r = {"cold_ms": one(), "times": {}}
    r["run"] = run_status(d, app, exe_of(d, spec["exe"]))
    edits = Edits(d, app)
    n = 0
    for sc in SCENARIOS:
        times = []
        for _ in range(reps):
            n += 1
            if sc != "no-op":
                edits.apply(sc, n)
            times.append(one())
            if sc != "no-op":
                edits.revert()
                one()
        r["times"][sc] = statistics.median(times)
    if tool == "cargo":
        dev = dev_scenarios(d, app, reps, prog, ["--locked", "--offline", "-q"], env)
        if "_failed" in dev:
            r["failed"] = dev.pop("_failed")
        r["times"].update(dev)
    return r


def check_rustc(app):
    """cargo builds the app with rustc: its output is expected.txt"""
    src = os.path.join(APPS_DIR, app)
    _, p = sh(["cargo", "run", "--locked", "-q", "--target-dir", os.path.join(ROOT, "out/realworld-rustc", app)], src)
    exp = os.path.join(src, "expected.txt")
    if not os.path.exists(exp):
        open(exp, "w").write(p.stdout)
        return "written"
    return "same" if open(exp).read() == p.stdout else "differs"


def markdown(results, header):
    out = [header, ""]
    out.append("| app | lines | crates | cold (s) | run | " + " | ".join(f"{s} (ms)" for s in SCENARIOS) + " | " + " | ".join(f"{s} (M instr.)" for s in SCENARIOS) + " |")
    out.append("|---|---:|---:|---:|---|" + "---:|" * (2 * len(SCENARIOS)))
    for r in results:
        if "error" in r:
            out.append(f"| {r['app']} | | | | error: {r['error']} |" + " |" * (2 * len(SCENARIOS)))
            continue
        t = " | ".join(f"{r['times'][s]:.0f}" for s in SCENARIOS)
        i = " | ".join(f"{r['instructions'][s]:.0f}" if s in r["instructions"] else "" for s in SCENARIOS)
        out.append(f"| {r['app']} | {r['lines']} | {r['crates']} | {r['cold_ms'] / 1e3:.1f} | {r['run']} | {t} | {i} |")
    tools = [t for t in TOOLS if any(t in r.get("tools", {}) for r in results)]
    if tools:
        names = ["zago", *tools]
        out += ["", "Every tool on the same apps: the time of each scenario (cold in s, the others in ms; - where the tool",
                "could not build the app), and whether the program prints expected.txt:", "",
                "| app | scenario | " + " | ".join(names) + " |", "|---|---|" + "---:|" * len(names)]
        for r in results:
            if "error" in r and not r.get("tools"):
                continue
            ts = r.get("tools", {})
            zago = None if "error" in r else r

            def cell(x, key):
                if x is None or "error" in x:
                    return "-"
                if key == "cold":
                    return f"{x['cold_ms'] / 1e3:.1f}"
                return f"{x['times'][key]:.0f}" if key in x["times"] else "-"
            for key in ["cold", *SCENARIOS, *DEV_SCENARIOS]:
                out.append(f"| {r['app']} | {key} | {cell(zago, key)} | " + " | ".join(cell(ts.get(t), key) for t in tools) + " |")
            runs = [zago["run"] if zago else "error"] + [ts[t].get("run", "error") if t in ts and "error" not in ts[t] else "error" for t in tools]
            out.append(f"| {r['app']} | run | " + " | ".join(runs) + " |")
        errs = [(r["app"], t, x["error"]) for r in results for t, x in r.get("tools", {}).items() if "error" in x]
        if errs:
            out += ["", "Where a tool could not build an app:", ""] + [f"- {a} / {t}: {e}" for a, t, e in errs]
        ratios = []
        for r in results:
            if "error" in r:
                continue
            for t in tools:
                c = r.get("tools", {}).get(t)
                if not c or "error" in c:
                    continue
                keys = SCENARIOS + DEV_SCENARIOS
                x = " | ".join(f"{r['times'][s] / c['times'][s]:.1f}x" if s in r["times"] and s in c["times"] else "-" for s in keys)
                ratios.append(f"| {r['app']} | {t} | {r['cold_ms'] / c['cold_ms']:.1f}x | {x} |")
        if ratios:
            keys = SCENARIOS + DEV_SCENARIOS
            out += ["", "zago's time over each tool's:", "", "| app | tool | cold | " + " | ".join(keys) + " |",
                    "|---|---|---:|" + "---:|" * len(keys), *ratios]
    kinds = sorted({k for r in results if "error" not in r for by in r["by_process"].values() for k in by})
    if kinds:
        out += ["", "Instructions (M) by process:", "", "| app | scenario | " + " | ".join(kinds) + " |", "|---|---|" + "---:|" * len(kinds)]
        for r in results:
            for s, by in r.get("by_process", {}).items():
                out.append(f"| {r['app']} | {s} | " + " | ".join(f"{by[k]:.0f}" if k in by else "" for k in kinds) + " |")
    stages = []
    for r in results:
        for k in r.get("phases", {}):
            if k not in stages:
                stages.append(k)
    if stages:
        out += ["", "Where an edit-app build's time goes (ms; zustc's stages from ZUSTC_PROF, zago's from --time):", "",
                "| app | " + " | ".join(stages) + " |", "|---|" + "---:|" * len(stages)]
        for r in results:
            if "phases" in r:
                out.append(f"| {r['app']} | " + " | ".join(f"{r['phases'][k]:.0f}" if k in r["phases"] else "" for k in stages) + " |")
    return "\n".join(out) + "\n"


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("apps", nargs="*")
    ap.add_argument("--reps", type=int, default=3)
    ap.add_argument("--no-valgrind", action="store_true")
    ap.add_argument("--rustc", action="store_true", help="check expected.txt with cargo (rustc) first")
    ap.add_argument("--tools", help="the build tools to compare with zago, comma-separated (cargo, blaze, forge; default: "
                    "cargo and those installed)")
    ap.add_argument("--no-cargo", action="store_true", help="leave cargo out of the comparison")
    ap.add_argument("--json")
    ap.add_argument("--markdown")
    a = ap.parse_args()
    apps = a.apps or sorted(os.listdir(APPS_DIR))
    if a.rustc:
        for app in apps:
            print(f"{app}: rustc output {check_rustc(app)}", file=sys.stderr)
    vg = not a.no_valgrind and shutil.which("valgrind") is not None
    if a.tools is not None:
        tools = [t for t in a.tools.split(",") if t]
        for t in tools:
            if t not in TOOLS:
                ap.error(f"unknown tool {t} (one of {', '.join(TOOLS)})")
            if not tool_bin(t):
                ap.error(f"{t} is not installed (${t.upper()}, or the PATH)")
    else:
        tools = [t for t in TOOLS if t == "cargo" or tool_bin(t)]
    if a.no_cargo:
        tools = [t for t in tools if t != "cargo"]

    def error_of(e):
        msg = str(e).strip().splitlines()
        return (msg[-1] if msg else repr(e))[:200]
    results = []
    for app in apps:
        try:
            r = measure(app, a.reps, vg)
        except Exception as e:  # (one app's failure does not hide the others)
            r = {"app": app, "error": error_of(e)}
            print(f"{app}: {e}", file=sys.stderr)
        r["tools"] = {}
        for t in tools:
            try:
                r["tools"][t] = measure_tool(app, a.reps, t)
            except Exception as e:  # (nor one tool's)
                r["tools"][t] = {"error": error_of(e)}
                print(f"{app} / {t}: {e}", file=sys.stderr)
        results.append(r)
    rustc = subprocess.run(["rustc", "--version"], capture_output=True, text=True).stdout.strip()

    def version(t):
        p = subprocess.run([tool_bin(t), *TOOLS[t].get("version", ["--version"])], capture_output=True, text=True)
        return (p.stdout.strip() or p.stderr.strip()).splitlines()[0] if (p.stdout or p.stderr).strip() else "?"
    vers = "".join(f"; {t}: {version(t)}" for t in tools if t != "cargo")
    md = markdown(results, f"zago (zustc, no -O), {rustc}'s proc-macro server{vers}; times: the median of {a.reps}.")
    print(md)
    if a.markdown:
        open(a.markdown, "w").write(md)
    if a.json:
        # (meta: what site/compare/ shows next to the numbers)
        commit = subprocess.run(["git", "rev-parse", "--short=9", "HEAD"], cwd=ROOT, capture_output=True, text=True).stdout.strip()
        cpu = next((l.split(":", 1)[1].strip() for l in open("/proc/cpuinfo") if l.startswith("model name")), "?") \
            if os.path.exists("/proc/cpuinfo") else "?"
        # (the checkout's commit names the zago measured only when zago is the one built from it, not one $ZAGO chose)
        built = "ZAGO" not in os.environ
        meta = {"date": time.strftime("%Y-%m-%d", time.gmtime()), "commit": commit if built else None,
                "machine": f"{os.cpu_count()} CPUs, {cpu}.",
                "versions": {"zust": f"main {commit}" if built else f"$ZAGO={ZAGO}", **{t: version(t) for t in tools}}}
        json.dump({"rustc": rustc, "tools": {t: version(t) for t in tools}, "reps": a.reps, "meta": meta, "results": results},
                  open(a.json, "w"), indent=1)


if __name__ == "__main__":
    main()
