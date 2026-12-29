#!/usr/bin/env python3
"""Compare offline native release builds of the Dioxus web counter.

Build release zago and prime Cargo's registry with
    cargo fetch --locked --manifest-path cratebench/ui/apps/dioxus/Cargo.toml
Then run from the repository root on Linux with 4 GiB of temporary space
    python3 bench/dioxus_bench.py --reps 4 --json /tmp/dioxus.json

Each run uses an isolated target and cache. Only a temporary copy is edited.
The browser launcher is replaced by a VirtualDom render so the resulting
native binary actually runs. This measures neither wasm nor browser startup.
The command immediately following a cold build is reported separately.
Each subsequent no-op sample must be free of compilation. Times include
process startup and linking, and exclude the executable's output checks.
"""

from pathlib import Path
import shutil
import subprocess
import tomllib

from app_bench import arguments, compare

FIXTURE = Path(__file__).resolve().parents[1] / "cratebench/ui/apps/dioxus"
PHASES = ("cold", "noop", "label", "initial", "undo")
RENDER = """let mut dom = VirtualDom::new(App);
    println!("{:?}", dom.rebuild_to_vec().edits);"""


def prepare(app, work):
    for name in ("Cargo.toml", "Cargo.lock"):
        shutil.copyfile(FIXTURE / name, app / name)
    shutil.copytree(FIXTURE / "src", app / "src")
    main = app / "src/main.rs"
    original = main.read_text()
    for token in ("dioxus::launch(App);", "Count: ", "|| 0"):
        if original.count(token) != 1:
            raise RuntimeError(f"unexpected counter source around {token!r}")
    source = original.replace("dioxus::launch(App);", RENDER)
    main.write_text(source)
    label = source.replace("Count: ", "Value: ")
    initial = label.replace("|| 0", "|| 7")
    return main, {"label": label, "initial": initial, "undo": source}, []


def probe(root, work, env, tool, phase, expected):
    result = subprocess.run([root / "ui-dioxus"], cwd=work, env=env, capture_output=True, timeout=30)
    value = {"label": b"Value: 0", "initial": b"Value: 7"}.get(phase, b"Count: 0")
    key = "cold" if phase in ("noop", "undo") else phase
    if (result.returncode or b'NewEventListener { name: "click"' not in result.stdout
            or b'CreateTextNode { value: "' + value + b'"' not in result.stdout
            or result.stdout != expected.setdefault(key, result.stdout)):
        raise RuntimeError(f"{tool} returned unexpected output after {phase}: {result!r}")


def main():
    args = arguments(__doc__)
    lock = tomllib.loads((FIXTURE / "Cargo.lock").read_text())
    version, = (p["version"] for p in lock["package"] if p["name"] == "dioxus")
    # Two versions of const-serialize-macro share a library name.
    compare(args, version, PHASES, prepare, probe, hosts=(25, 20, 19), release=True, settle=True)


if __name__ == "__main__":
    main()
