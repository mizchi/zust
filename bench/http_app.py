"""Compare the locked loopback CLI and service on clean and edited builds (#2497)."""

import argparse
import difflib
import http.client
import json
import os
from pathlib import Path
import re
import selectors
import shutil
import subprocess
import tempfile
import time

ROOT = Path(__file__).resolve().parents[1]
APP = ROOT / "cratebench/realworld/apps/http"


def line(server):
    deadline = time.monotonic() + 10
    data = bytearray()
    with selectors.DefaultSelector() as poll:
        poll.register(server.stdout, selectors.EVENT_READ)
        while len(data) < 128 and poll.select(max(0, deadline - time.monotonic())):
            char = os.read(server.stdout.fileno(), 1)
            if char == b"\n":
                return data.decode()
            if not char or time.monotonic() >= deadline:
                break
            data.extend(char)
    raise RuntimeError(f"expected server output, got {data!r} (exit {server.poll()})")


def probe(directory, key):
    server = subprocess.Popen([directory / "service"], stdout=subprocess.PIPE)
    try:
        address = line(server)
        if not re.fullmatch(r"127\.0\.0\.1:[0-9]{1,5}", address):
            raise RuntimeError(f"unexpected listen address {address!r}")

        def command(*args):
            proc = subprocess.run([directory / "client", "--url", "http://" + address, *args],
                                  text=True, capture_output=True, timeout=10)
            return [proc.returncode, proc.stdout, proc.stderr]

        def request(method, path, body=None):
            conn = http.client.HTTPConnection(address, timeout=5)
            try:
                conn.request(method, path, body, {"Content-Type": "application/json"})
                reply = conn.getresponse()
                data = reply.read()
                return [reply.status, json.loads(data) if data else None]
            finally:
                conn.close()

        return {
            "valid": command("--name", "world"),
            "wire": request("POST", "/hello", json.dumps({key: "rust"})),
            "bad": command("--name", "world", "--bad"),
            "missing": command(),
            "cancel": command("--name", "world", "--cancel"),
            "started": line(server),
            "after": command("--name", "again"),
            "shutdown": request("GET", "/stop"),
            "service": server.wait(timeout=6),
        }
    finally:
        if server.poll() is None:
            server.kill()
            server.wait(timeout=5)
        server.stdout.close()


def compare(want, got, label):
    if want != got:
        def lines(result):
            return json.dumps(result, sort_keys=True, indent=2).splitlines(keepends=True)
        diff = difflib.unified_diff(lines(want), lines(got), "expected", label)
        raise SystemExit("".join(diff))
    print(f"{label} passed", flush=True)


def edit(path, before, after):
    source = path.read_text()
    if source.count(before) != 1:
        raise ValueError(f"expected one {before!r} in {path}")
    path.write_text(source.replace(before, after))


def run(directory, zago):
    shutil.copytree(APP, directory, ignore=shutil.ignore_patterns("target"))
    tools = [("cargo", "debug")]
    if zago:
        tools.append((zago, "zust/debug"))
    key, greeting = "name", "hello"
    for step in ("base", "derive", "handler"):
        if step == "derive":
            edit(directory / "messages/src/lib.rs", "pub name:", '#[serde(rename = "user")]\n    pub name:')
            key = "user"
        elif step == "handler":
            edit(directory / "service/src/main.rs", '"hello {}"', '"hi {}"')
            greeting = "hi"
        expected = {
            "valid": [0, f"200 {greeting} world\n", ""],
            "wire": [200, {key: greeting + " rust"}],
            "bad": [0, "400\n", ""],
            "missing": [2, "", "error: the following required arguments were not provided:\n  --name <NAME>\n"],
            "cancel": [0, "cancelled\n", ""],
            "started": "pending",
            "after": [0, f"200 {greeting} again\n", ""],
            "shutdown": [200, None],
            "service": 0,
        }
        for tool, subdir in tools:
            for build in (["warm", "fresh"] if step != "base" else ["initial"]):
                target = directory / "target" / ("fresh-" + step if build == "fresh" else "incremental")
                label = f"{step} {Path(tool).name} {build}"
                print(f"Building {label}", flush=True)
                subprocess.run([tool, "build", "--frozen", "-j4"], check=True, cwd=directory,
                               env=dict(os.environ, CARGO_TARGET_DIR=str(target)), timeout=1200)
                compare(expected, probe(target / subdir, key), label)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--cargo-only", action="store_true", help="validate the reference behavior alone")
    parser.add_argument("--zago", type=Path, default=ROOT / "target/release/zago")
    args = parser.parse_args()
    with tempfile.TemporaryDirectory(prefix="zust-http-") as tmp:
        run(Path(tmp) / "app", None if args.cargo_only else args.zago.resolve())


if __name__ == "__main__":
    main()
