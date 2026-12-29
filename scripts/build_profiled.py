#!/usr/bin/env python3
"""Build profiled Linux tools using an isolated application and editor session."""
import argparse
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile

ROOT = Path(__file__).resolve().parents[1]
HOST = "x86_64-unknown-linux-gnu"
MUSL = "x86_64-unknown-linux-musl"
TOOLS = ["zago", "zustc", "zust-analyzer"]


def toolchain(static):
    version = subprocess.check_output(["rustc", "-vV"], text=True)
    if f"host: {HOST}" not in version.splitlines():
        sys.exit(f"This build currently requires a {HOST} Rust host.")
    sysroot = Path(subprocess.check_output(["rustc", "--print", "sysroot"], text=True).strip())
    lib = sysroot / "lib" / "rustlib"
    merge = lib / HOST / "bin" / "llvm-profdata"
    if not merge.is_file():
        sys.exit("Install the matching LLVM tools with rustup component add llvm-tools-preview")
    if static and not (lib / MUSL / "lib").is_dir():
        sys.exit(f"Install the static CLI target with rustup target add {MUSL}")
    return merge


def build(work, flag):
    # Explicit --target keeps instrumentation out of build scripts and proc macros.
    env = dict(os.environ, CARGO_TARGET_DIR=str(work))
    key = "CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUSTFLAGS"
    if "CARGO_ENCODED_RUSTFLAGS" in env:
        extra = env["CARGO_ENCODED_RUSTFLAGS"].split("\x1f")
    else:
        extra = env.get("RUSTFLAGS", env.get(key, "")).split()
    env["CARGO_ENCODED_RUSTFLAGS"] = "\x1f".join([f for f in extra if f] + [flag])
    packages = [arg for name in TOOLS for arg in ("-p", name)]
    subprocess.run(["cargo", "build", "--release", "--locked", "--target", HOST, *packages],
                   cwd=ROOT, env=env, check=True)
    return work / HOST / "release"


def train_application(tools, scratch):
    app = scratch / "catalog"
    shutil.copytree(ROOT / "scripts" / "pgo", app, ignore=shutil.ignore_patterns("target"))
    subprocess.run(["cargo", "fetch", "--locked", "--target", HOST], cwd=app, check=True)
    zago = tools / "zago"
    flags = ["--proc-macro-compiler", "zustc", "--offline", "--locked", "-j", "4"]
    source = app / "src" / "main.rs"
    for action in ("build", "build", "edit", "check"):
        if action == "edit":
            source.write_text(source.read_text().replace("Oak:7", "Oak:8"))
            action = "build"
        subprocess.run([zago, action, *flags], cwd=app, check=True)
    exe = app / "target" / "zust" / "debug" / "catalog"
    output = subprocess.check_output([exe], cwd=app, text=True)
    if output.splitlines() != ['{"name":"Oak","count":8}', '{"name":"Maple","count":4}']:
        sys.exit(f"Unexpected training application output: {output!r}")


def train_editor(tools):
    sys.path.insert(0, str(ROOT / "bench"))
    import lsp_parity

    for source, name in [("crates/zago/src/compile.rs", "prebuild_workers"),
                         ("crates/core/src/session/build.rs", "build_workspace_with_seed")]:
        target = dict(root=str(ROOT), open=source, queries=["Options", "WorkspaceInputs", name],
                      ready=[name, name])
        result, *_ = lsp_parity.run({"zustc": [str(tools / "zust-analyzer")]}, target, 16, 30)
        if not result["zustc"]:
            sys.exit(f"Failed to open {source} for the editor profile")


def train(tools, scratch):
    os.environ.update(LLVM_PROFILE_FILE=str(scratch / "%m.profraw"),
                      ZUST_STORE=str(scratch / "store"), XDG_CACHE_HOME=str(scratch / "cache"))
    os.environ.pop("CARGO_TARGET_DIR", None)
    train_application(tools, scratch)
    for name in ["borrowed_series", "async_closure_captures", "assert_message_closures",
                 "associated_index_closure"]:
        source = ROOT / "tests" / "acg" / (name + ".rs")
        for args in [["check", source], [source, "-o", name]]:
            subprocess.run([tools / "zustc", *args, "--edition=2021"], cwd=scratch, check=True)
    train_editor(tools)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--static-cli", action="store_true",
                        help="use a static musl zustc to reduce startup cost")
    parser.add_argument("--offline", action="store_true", help="use cached dependencies only")
    parser.add_argument("--output", type=Path, default=ROOT / "target" / "profiled")
    args = parser.parse_args()
    merge = toolchain(args.static_cli)
    if args.offline:
        os.environ["CARGO_NET_OFFLINE"] = "true"
    output = args.output.resolve()
    work = output / "build"
    work.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=output) as d:
        scratch = Path(d)
        instrumented = build(work, f"-Cprofile-generate={work / 'raw'}")
        saved = os.environ.copy()
        try:
            train(instrumented, scratch)
        finally:
            os.environ.clear()
            os.environ.update(saved)
        # A fresh path makes Cargo invalidate profile-use builds on retraining.
        profile = scratch / "merged.profdata"
        raw = sorted(scratch.glob("*.profraw"))
        if len(raw) < len(TOOLS):
            sys.exit("Missing profile data for one or more tools")
        subprocess.run([merge, "merge", "-o", profile, *raw], check=True)
        optimized = build(work, f"-Cprofile-use={profile}")
        cli = optimized / "zustc"
        if args.static_cli:
            subprocess.run(["cargo", "rustc", "--target", MUSL, "--release", "--locked",
                            "--bin", "zustc", "--", "-C", "relocation-model=static"],
                           cwd=ROOT, env=dict(os.environ, CARGO_TARGET_DIR=str(work)), check=True)
            cli = work / MUSL / "release" / "zustc"
        dest = output / "bin"
        dest.mkdir(exist_ok=True)
        for name in TOOLS:
            shutil.copy2(cli if name == "zustc" else optimized / name, scratch / name)
            (scratch / name).replace(dest / name)
    print(f"Built {dest}")


if __name__ == "__main__":
    main()
