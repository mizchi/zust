"""Measure the full self-host milestones independently of the fast PR checks."""
import argparse
from collections import Counter
import json
import os
from pathlib import Path
import re
import subprocess
import sys

ROOT = Path(__file__).resolve().parents[2]
OUT = ROOT / "out/selfhost/full"
BIN = Path(os.environ.get("CARGO_TARGET_DIR", "target")) / "release"


def run(name, cmd, output=None):
    log = OUT / (name + ".log")
    print("+", *cmd, flush=True)
    with log.open("wb") as stream:
        result = subprocess.run(cmd, stdout=output or stream, stderr=stream)
    text = log.read_text(errors="replace")
    if result.returncode:
        print(text[-2000:], flush=True)
    if result.returncode < 0:
        raise RuntimeError(f"{name} killed by signal {-result.returncode}")
    return result.returncode, text


def counts(status, text):
    errors = Counter(re.findall(r"^error: crate `([^`]+)`:", text, re.M))
    blocked = re.findall(r"^warning: crate `([^`]+)` not checked:", text, re.M)
    if status == 0:
        if errors or blocked or not re.search(r"Finished checking [1-9]\d* crates? in ", text):
            raise ValueError("incomplete zago check")
    else:
        summary = re.search(r"^error: (\d+) errors? in (\d+) crates?$", text, re.M)
        if status != 1 or not summary or not errors or tuple(map(int, summary.groups())) != (sum(errors.values()), len(errors)):
            raise ValueError("zago check failed without a matching diagnostic summary")
    return {"errors": dict(errors), "blocked": sorted(blocked)}


def workspace(baseline):
    result = counts(*run("workspace", [BIN / "zago", "check", "--locked", "--workspace"]))
    for member in baseline["build"]:
        status, _ = run("build-" + member, [BIN / "zago", "build", "--locked", "-p", member])
        if status:
            raise RuntimeError(f"zago build -p {member} failed")
    return dict(result, build=baseline["build"])


def bundle():
    src = OUT / "compiler_main.rs"
    stages = [
        ("generate", [sys.executable, "tests/selfhost/build_compiler.py", OUT]),
        ("rustc", ["rustc", "--edition=2024", "-Awarnings", "--emit=metadata", src, "-o", OUT / "compiler.rmeta"]),
        ("check", [BIN / "zustc", "check", "--edition=2024", "--no-cache", src]),
        ("stage1", [BIN / "zustc", "--edition=2024", "--backend=minclif", "--no-cache",
                    "--keep-obj", "-j", os.environ.get("SELFHOST_JOBS", "2"), "-O", src, "-o", OUT / "stage1"]),
        ("bootstrap", ["tests/selfhost_compiler.sh", "--bootstrap-only"]),
        ("full", ["tests/selfhost_compiler.sh"]),
    ]
    for index, (name, cmd) in enumerate(stages):
        if index == 0:
            with src.open("wb") as output:
                status, _ = run(name, cmd, output)
            if not src.stat().st_size:
                raise RuntimeError("empty compiler bundle")
        else:
            status, _ = run(name, cmd)
        if status:
            print(f"Stopped at {name}, see {OUT / (name + '.log')}")
            return {"stage": index}
        print(f"Passed stage {index + 1} ({name})")
    return {"stage": len(stages)}


def compare(before, after):
    if "stage" in before:
        if after["stage"] < before["stage"]:
            raise ValueError(f"bundle regressed from stage {before['stage']} to {after['stage']}")
        return
    failures = []
    for name, count in after["errors"].items():
        limit = before["errors"].get(name, 0)
        if count > limit:
            failures.append(f"{name} has {count} errors (limit {limit})")
    for name in sorted(set(after["blocked"]) - set(before["blocked"])):
        failures.append(f"{name} is newly blocked")
    if failures:
        raise ValueError("\n".join(failures))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("job", choices=["workspace", "bundle"])
    mode = parser.add_mutually_exclusive_group(required=True)
    mode.add_argument("--check", action="store_true")
    mode.add_argument("--write", action="store_true")
    args = parser.parse_args()
    os.chdir(ROOT)
    OUT.mkdir(parents=True, exist_ok=True)
    path = Path(__file__).with_name(args.job + ".json")
    before = json.loads(path.read_text())
    after = workspace(before) if args.job == "workspace" else bundle()
    print(json.dumps(after, sort_keys=True))
    compare(before, after)
    if after != before:
        if args.write:
            path.write_text(json.dumps(after, indent=2, sort_keys=True) + "\n")
            print(f"Updated {path}")
        else:
            print(f"Improvement! Run python3 tests/selfhost/ratchet.py {args.job} --write")


if __name__ == "__main__":
    try:
        main()
    except (ValueError, RuntimeError, OSError) as error:
        sys.exit(str(error))
