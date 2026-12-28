#!/usr/bin/env python3
"""Compare cold builds and edits of the real similarity-rs CLI, with no rustc fallback.

From the zust root on Linux, build release zago and run
    python3 bench/similarity_bench.py /path/to/mizchi/similarity --reps 3 --json /tmp/sim.json
The local checkout must contain REV and Cargo must already have its locked dependencies
(cargo fetch --locked at that revision). Only archived copies are built and edited.
Use an executable filesystem with about 2 GiB free for temporary files.

Wall time includes process startup and linking. The cold target and XDG cache start
empty for each tool in each round. Registry downloads and the OS page cache are warm.
Record the first repeat separately, including any recompilation. The no-op number
is the median of the next three builds, all without recompilation. Each edit builds
on the preceding one. The second edit changes which duplicates are reported, and
undo restores both.
"""

import subprocess

from app_bench import arguments, compare

REV = "8fa7879ac88e80f2c98c00e331f8ad19aa1a33bc"
PHASES = ("cold", "noop", "message", "threshold", "undo")
PROBE = """pub fn scale(records: &[i64]) -> i64 {
    let mut result = 0;
    for value in records {
        if *value > 0 {
            result += value * 2;
        } else {
            result -= 1;
        }
    }
    result
}
"""


def probe(root, work, env, tool, phase, expected):
    result = subprocess.run([root / "similarity-rs", "-m", "3", "--fail-on-duplicates", "dups.rs"],
                           cwd=work, env=env, capture_output=True, timeout=30)
    banner = b"Inspecting Rust" if phase in ("message", "threshold") else b"Analyzing Rust"
    status = 0 if phase == "threshold" else 1
    if (result.returncode != status or banner not in result.stdout
            or (b"Duplicates in dups.rs" in result.stdout) != bool(status)
            or result.stdout != expected.setdefault("cold" if phase in ("noop", "undo") else phase, result.stdout)):
        raise RuntimeError(f"{tool} returned unexpected output after {phase}: {result!r}")


def main():
    args = arguments(__doc__, checkout=True)
    archive = subprocess.check_output(["git", "archive", REV], cwd=args.checkout)

    def prepare(app, work):
        subprocess.run(["tar", "-xf", "-"], input=archive, cwd=app, check=True)
        (work / "dups.rs").write_text(PROBE + PROBE.replace("scale", "rebalance"))
        main = app / "crates/similarity-rs/src/main.rs"
        source = main.read_text()
        message = source.replace("Analyzing Rust", "Inspecting Rust", 1)
        threshold = message.replace("resolved.threshold,", "1.0,", 1)
        edits = {"message": message, "threshold": threshold, "undo": source}
        return main, edits, ["-p", "similarity-rs"]

    compare(args, REV, PHASES, prepare, probe, hosts=(25, 8, 8), settle=True)


if __name__ == "__main__":
    main()
