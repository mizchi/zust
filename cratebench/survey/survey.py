#!/usr/bin/env python3
"""How much of crates.io's most used code does zustc build? A survey of the top crates, in temporary directories.

usage (at the repository root, after `cargo build --release -p zustc -p zago`; needs the network for crates.io):
  python3 cratebench/survey/survey.py list [--top N] [--extend]
                                                         refresh crates.tsv: the top N crates by recent downloads
                                                         (--extend: keep the crates listed, add the next ones)
  python3 cratebench/survey/survey.py lock [--no-fetch]  resolve Cargo.lock (and Cargo-2.lock…): the probes' locks
  python3 cratebench/survey/survey.py run [NAME ..] [-j P] [--tests] [--work DIR] [--commit SHA] [--history]
                                                         survey, then write results.json and CRATES_SUPPORT.md
  python3 cratebench/survey/survey.py report [--commit SHA] [--history]
                                                         CRATES_SUPPORT.md (and a history.tsv row) from results.json

Nothing is vendored. For each crate of crates.tsv, `run` writes a probe package in the work directory (by default
$TMPDIR/zust-crate-survey; it is deleted and made again): a library whose one dependency is that crate, pinned with
`=`, with its default features, and the versions of Cargo.lock (the probes resolved together; cargo drops what a probe
does not use). cargo fetches the sources from crates.io. Then, for x86_64 Linux:
  1. `zago check`: the errors zustc reports in each crate of the probe's graph (a crate's errors do not stop the
     check of the others). This is a lower bound of what is left: zustc stops reading a crate at a syntax or macro
     error, and checks each function only up to its first error.
  2. `zago build`, when the check found nothing: the crate and its dependencies compiled and linked.
  3. with --tests, for the crates that build: the crate's own tests (lib, bins, tests/; not doc tests), copied from
     its crates.io package into the work directory, under `cargo test` and `zago test`, compared test by test.
A crate's status is the first of: graph-fail (zago cannot plan the graph), errors (its own code has errors),
blocked (its code is fine or unread, a dependency's is not), build-fail, runtime-fail, builds. Proc-macro profiles
compile and run a consumer using a native zustc worker. The report counts profiles that have a probe.
"""
import argparse
import collections
import concurrent.futures
import datetime
import functools
import glob
import json
import os
import re
import shutil
import subprocess
import sys
import tempfile
import time
import tomllib
import urllib.request
from pathlib import Path

import ratchet

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(os.path.dirname(HERE))

sys.path.insert(0, os.path.dirname(HERE))
from test import zago_outcomes

LIST = os.path.join(HERE, "crates.tsv")
LOCK = os.path.join(HERE, "Cargo.lock")
RESULTS = os.path.join(HERE, "results.json")
PASSING = Path(HERE) / "passing.txt"
HISTORY = os.path.join(HERE, "history.tsv")
DOC = os.path.join(ROOT, "CRATES_SUPPORT.md")
TODO = os.path.join(ROOT, "TODO.md")
ZAGO = os.environ.get("ZAGO") or os.path.join(os.environ.get("CARGO_TARGET_DIR") or os.path.join(ROOT, "target"), "release/zago")
TARGET = "x86_64-unknown-linux-gnu"
WASM_TARGET = "wasm32-unknown-unknown"
WASM_CONSUMERS = ("js-sys", "wasm-bindgen", "wit-bindgen")
LINUX_CONSUMERS = {
    "r-efi": 'pub fn guid_tail() -> u8 {\n'
             '    let guid = r_efi::base::Guid::from_fields(0, 0, 0, 0, 0, &[10, 11, 12, 13, 14, 15]);\n'
             '    guid.as_fields().5[5]\n}\n',
    "redox_syscall": 'use syscall::io::{Io, MmioPtr};\n'
                     'pub fn memory_round_trip(cell: &mut u32, value: u32) -> u32 {\n'
                     '    let mut register = unsafe { MmioPtr::new(cell) };\n'
                     '    register.write(value);\n'
                     '    register.read()\n}\n',
    "wasm-bindgen-shared": 'pub fn export_name() -> String {\n'
                           '    wasm_bindgen_shared::struct_function_export_name("Widget", "open")\n}\n',
    "windows-link": 'windows_link::link!("c" "C" fn abs(value: i32) -> i32);\n'
                    'pub fn absolute(value: i16) -> i32 {\n'
                    '    let function: abs = abs;\n'
                    '    unsafe { function(i32::from(value)) }\n}\n',
    "windows-result": 'pub fn succeeded(code: i32) -> bool {\n'
                      '    windows_result::HRESULT(code).is_ok()\n}\n',
    "windows-strings": 'pub fn round_trip(input: &str) -> String {\n'
                       '    let wide = windows_strings::HSTRING::from(input);\n'
                       '    format!("{}", wide.display())\n}\n',
}
NATIVE_MACRO_PROBES = Path(HERE) / "native_macro_probes"
MACRO_COMPANIONS = {
    "wasm-bindgen-macro": {"wasm-bindgen": ""},
    "clap_derive": {"clap": ""},
    "darling_macro": {"darling": "", "syn": ""},
    "futures-macro": {"futures": ""},
    "pin-project-internal": {"pin-project": ""},
    "prost-derive": {"prost": ""},
    "ref-cast-impl": {"ref-cast": ""},
    "serde_derive": {"serde": "", "serde_json": ""},
    "strum_macros": {"strum": ""},
    "thiserror-impl": {"thiserror": ""},
    "time-macros": {"time": ""},
    "tokio-macros": {"tokio": "rt"},
    "tracing-attributes": {"tracing": ""},
    "yoke-derive": {"yoke": ""},
    "zerocopy-derive": {"zerocopy": "derive"},
    "zerofrom-derive": {"zerofrom": ""},
    "zerovec-derive": {"zerovec": "alloc,derive"},
}
TIMEOUT = 900
# (a step of a probe the ratchet does not protect, measured only: a crate zustc loops on costs less of the survey)
MEASURE_TIMEOUT = 300
UA = "zust-crate-survey (https://github.com/mizchi/zust)"
# Platform-specific crates are skipped unless the survey has a probe for their target.
OTHER_PLATFORM = re.compile(r"^(windows|winapi|winreg|core-foundation|core-graphics|security-framework|system-configuration|"
                            r"block2|dispatch2|kqueue|r-efi|wasi|wasip|redox_|wasm-bindgen|js-sys|"
                            r"web-sys|wit-bindgen|objc|android|ndk|hermit-abi|libredox|cocoa|io-kit)")
# (a kind set by hand in crates.tsv, which `list` keeps: a crate rustc does not build on x86_64 Linux either, whatever
#  its features, such as a release that is only a compile_error!)
UNBUILDABLE = "unbuildable"


def probed(r):
    """whether the survey probes a row of crates.tsv: not one for another platform (unless the survey has a probe for
    its target), nor one rustc does not build"""
    return r["kind"] == "lib" or wasm_profile(r)
STATUSES = ["builds", "build-fail", "runtime-fail", "blocked", "errors", "panic", "graph-fail", "timeout", "fetch-fail", "survey-error"]


def panic_of(code, err):
    """zago (or zustc in it) panicked: exit 101 or rust's "panicked at". The panic's message, as an error of its own
    (#345: a panicking check was read as a clean one), else None"""
    if code is None or code == 0 or (code != 101 and "panicked at" not in err):
        return None
    lines = err.splitlines()
    for i, l in enumerate(lines):
        if "panicked at" in l:
            # (`thread 'main' panicked at src/x.rs:15:5:` then the message on the next line)
            msg = lines[i + 1].strip() if i + 1 < len(lines) and l.rstrip().endswith(":") else l.split("panicked at", 1)[1].strip()
            where = l.split("panicked at", 1)[1].strip().rstrip(":")
            return f"zago panicked at {where}: {msg}" if msg and msg != where else f"zago panicked at {where}"
    return f"zago exited with 101: {(lines or [''])[-1].strip()}"


def sh(cmd, cwd=None, env=None, timeout=TIMEOUT):
    t = time.time()
    try:
        p = subprocess.run(cmd, cwd=cwd, capture_output=True, text=True, env={**os.environ, **(env or {})}, timeout=timeout)
        return p.returncode, p.stdout, p.stderr, time.time() - t
    except subprocess.TimeoutExpired as e:
        out = e.stdout or ""
        if isinstance(out, bytes):
            out = out.decode("utf-8", "replace")
        return None, out, f"timeout ({timeout} s)", time.time() - t


def n_top():
    with open(LIST) as h:
        return int(re.match(r"# The top (\d+) crates\b", h.readline())[1])


def read_list():
    rows = []
    top = n_top()
    for line in open(LIST):
        if line.startswith("#") or not line.strip():
            continue
        rank, name, version, downloads, kind, category, features = (line.rstrip("\n").split("\t") + [""] * 7)[:7]
        rank = int(rank)
        # Keep the ID of a ranked probe when its feature profile changes. Give additional profiles their own IDs.
        probe_id = f"{name}[{features}]" if rank > top and features else name
        rows.append(dict(id=probe_id, rank=rank, name=name, version=version, downloads=int(downloads),
                         kind=kind, category=category or "other", features=features))
    return rows


# (the survey's categories: crates of one kind tend to stop zustc in the same places)
CATEGORIES = {
    "helpers": "language helpers",
    "data-structures": "data structures and buffers",
    "text": "text, parsing, regex, Unicode",
    "serialization": "serialization, encodings, compression",
    "numeric": "numbers, math, random",
    "crypto-hash": "cryptography, hashing, checksums, TLS",
    "async": "async and concurrency",
    "network": "network and web",
    "system": "OS, FFI, files",
    "build-macro": "build scripts and proc-macro support",
    "cli-log-errors": "errors, logging, CLI, terminal",
    "i18n": "internationalization (ICU4X)",
    "time": "date and time",
    "embedded": "embedded and no_std",
    "data-cloud": "databases, data frames and cloud SDKs",
    "graphics": "images, graphics and GUI",
    "other": "other",
}
# (crates.io's category slugs, first match wins)
SLUGS = [("embedded", "embedded"), ("development-tools::procedural-macro-helpers", "build-macro"),
         ("development-tools::build-utils", "build-macro"), ("internationalization", "i18n"), ("localization", "i18n"),
         ("date-and-time", "time"), ("cryptography", "crypto-hash"), ("authentication", "crypto-hash"),
         ("asynchronous", "async"), ("concurrency", "async"), ("network-programming", "network"),
         ("web-programming", "network"), ("encoding", "serialization"), ("value-formatting", "serialization"),
         ("parser-implementations", "text"), ("parsing", "text"), ("text-processing", "text"),
         ("data-structures", "data-structures"), ("memory-management", "data-structures"), ("mathematics", "numeric"),
         ("science", "numeric"), ("algorithms", "numeric"), ("os", "system"), ("filesystem", "system"),
         ("external-ffi-bindings", "system"), ("api-bindings", "system"), ("hardware-support", "system"),
         ("command-line-interface", "cli-log-errors"), ("command-line-utilities", "cli-log-errors"),
         ("development-tools", "cli-log-errors"), ("rust-patterns", "helpers"), ("no-std", "helpers")]
# (where crates.io's categories say little or mislead: by name)
BY_NAME = [
    (r"^(fnv|foldhash|ahash|rustc-hash|siphasher|crc32fast|crc|adler2?|simd-adler32|sha1|sha2|sha3|md-5|digest|block-buffer|"
     r"crypto-common|hmac|subtle|zeroize|const-oid|der|spki|pkcs8|signature|cipher|chacha20|ring|rustls.*|untrusted|"
     r"webpki-roots|tokio-rustls|hyper-rustls|aws-lc.*|blake3|xxhash-rust|twox-hash)$", "crypto-hash"),
    (r"^(getrandom|rand|rand_core|rand_chacha|ppv-lite86|fastrand|num-.*|libm|half|typenum|generic-array|hybrid-array)$", "numeric"),
    (r"^(anyhow|thiserror.*|log|tracing.*|displaydoc|env_logger|anstyle.*|anstream|colorchoice|is_terminal_polyfill|"
     r"nu-ansi-term|clap.*|strsim)$", "cli-log-errors"),
    (r"^(syn|quote|proc-macro2|unicode-ident|prettyplease|darling.*|synstructure|ident_case|proc-macro-crate|cc|autocfg|"
     r"version_check|pkg-config|shlex|rustc_version|cfg_aliases|find-msvc-tools|vcpkg|jobserver|glob)$", "build-macro"),
    (r"^(memchr|aho-corasick|regex.*|unicode-.*|utf8_iter|utf8parse|nom|winnow|minimal-lexical|encoding_rs|heck|"
     r"convert_case|matchers|bstr)$", "text"),
    (r"^(libc|rustix|linux-raw-sys|errno|nix|tempfile|walkdir|same-file|libloading|signal-hook.*|openssl-probe|memmap2|"
     r"object|cpufeatures)$", "system"),
    (r"^(icu_.*|zerovec.*|yoke.*|tinystr|writeable|litemap|zerotrie|potential_utf|zerofrom.*|idna_adapter)$", "i18n"),
    (r"^(idna|url|form_urlencoded|percent-encoding|httparse|httpdate|mime|ipnet|http.*|hyper.*|h2|tower.*|axum.*|"
     r"reqwest|quinn.*|socket2|matchit|serde_urlencoded)$", "network"),
    (r"^(toml.*|serde.*|schemars|prost.*|quick-xml|base64|base64ct|hex|data-encoding|itoa|ryu|zmij|miniz_oxide|zlib-rs|"
     r"flate2)$", "serialization"),
    (r"^itertools$", "helpers"),
    (r"^(bytes|smallvec|arrayvec|tinyvec|slab|indexmap|hashbrown|hashlink|bit-vec|bit-set|fixedbitset|petgraph|"
     r"sharded-slab|lru-slab|bumpalo|allocator-api2|phf.*)$", "data-structures"),
    (r"^(cfg-if|once_cell|lazy_static|either|scopeguard|static_assertions|pin-project.*|rustversion|equivalent|"
     r"stable_deref_trait|memoffset|bytemuck|zerocopy.*|ref-cast.*|dyn-clone|derive_more|strum.*|semver|uuid|"
     r"tinyvec_macros)$", "helpers"),
    (r"^(futures.*|mio|parking_lot.*|lock_api|crossbeam.*|rayon.*|event-listener|atomic-waker|want|try-lock|"
     r"sync_wrapper|thread_local|spin|portable-atomic|tokio.*)$", "async"),
    (r"^(chrono|time|time-.*|iana-time-zone|deranged|powerfmt|num-conv)$", "time"),
    (r"^(aws-.*|sqlx.*|rusqlite|libsqlite3-sys|redis|postgres-.*|tokio-postgres|deadpool.*|object_store|arrow.*|"
     r"opentelemetry.*|prometheus|sketches-ddsketch)$", "data-cloud"),
    (r"^(png|gif|tiff|image|zune-.*|fdeflate|weezl|color_quant|fax|moxcms|tiny-skia.*|kurbo|palette|plotters.*|x11rb.*|"
     r"x11-dl|raw-window-handle|dpi|keyboard-types|calloop|arboard|core-graphics.*|aligned-vec)$", "graphics"),
    # (a crate's derive or attribute macros, by the name they usually have)
    (r"^.+[-_](derive|macros?|impl|attr2?|codegen)$", "build-macro"),
]


def category_of(name, slugs):
    for pat, cat in BY_NAME:
        if re.match(pat, name):
            return cat
    for s in slugs:
        for pre, cat in SLUGS:
            if s == pre or s.startswith(pre + "::"):
                return cat
    return "other"


# ---- list: the top crates by recent downloads ----

def api(path):
    req = urllib.request.Request("https://crates.io/api/v1/" + path, headers={"User-Agent": UA})
    data = json.load(urllib.request.urlopen(req, timeout=60))
    time.sleep(1)  # (crates.io's crawler policy: one request a second)
    return data


def list_spans():
    """the parts of crates.tsv's top N, each ranked on its own date: [(first rank, last rank, date)]"""
    with open(LIST) as h:
        head = h.readline()
    spans = [(int(a), int(b), d) for a, b, d in re.findall(r"ranks (\d+)-(\d+) on (\d{4}-\d\d-\d\d)", head)]
    if not spans:
        m = re.search(r" on (\d{4}-\d\d-\d\d)", head)
        spans = [(1, n_top(), m[1] if m else "?")]
    return spans


def cmd_list(a):
    # (the categories already in the list are kept: they may have been corrected by hand)
    old = read_list() if os.path.exists(LIST) else []
    known = {r["name"]: r["category"] for r in old}
    unbuildable = {(r["name"], r["version"]) for r in old if r["kind"] == UNBUILDABLE}
    # With --extend, the top rows already listed keep their rank, version and downloads (the profiles the ratchet
    # protects are measured as before), and the list grows with the most downloaded crates it does not have yet.
    old_top = n_top() if old else 0
    kept = [r for r in old if r["rank"] <= old_top] if a.extend else []
    if len(kept) > a.top:
        sys.exit(f"--extend keeps the {len(kept)} crates listed: --top must be at least that")
    # (the versions listed before, by profile: an extended list keeps them, for an extra.tsv row too)
    before = {(r["name"], r["features"]): r for r in old} if a.extend else {}
    listed = {r["name"] for r in kept}
    top, page = [], 1
    while len(kept) + len(top) < a.top:
        data = api(f"crates?sort=recent-downloads&per_page=100&page={page}")
        if not data["crates"]:
            break
        for c in data["crates"]:
            if c["name"] not in listed and len(kept) + len(top) < a.top:
                listed.add(c["name"])
                top.append(c)
        page += 1
    rows = [[r["rank"], r["name"], r["version"], r["downloads"], r["kind"], r["category"], r["features"]] for r in kept]
    for c in top:
        name = c["name"]
        cat = known.get(name) or category_of(name, api(f"crates/{name}")["crate"].get("categories") or [])
        kind = "other-platform" if name not in LINUX_CONSUMERS and OTHER_PLATFORM.match(name) else "lib"
        version = before[name, ""]["version"] if (name, "") in before else c.get("max_stable_version") or c["newest_version"]
        kind = UNBUILDABLE if (name, version) in unbuildable else kind
        rows.append([len(rows) + 1, name, version, c["recent_downloads"] or 0, kind, cat, ""])
    top_rows = {row[1]: row for row in rows}
    n = len(rows)
    for line in open(os.path.join(HERE, "extra.tsv")):
        if line.startswith("#") or not line.strip():
            continue
        name, features, cat, _why, *mode = line.rstrip("\n").split("\t")
        features = "" if features == "-" else features
        if mode == ["top"] and name in top_rows:
            top_rows[name][6] = features
            continue
        if name in top_rows and top_rows[name][6] == features:
            continue  # (the top N have this profile already)
        if (name, features) in before:
            r = before[name, features]
            rows.append([len(rows) + 1, name, r["version"], r["downloads"], "lib", cat, features])
            continue
        c = api(f"crates/{name}")["crate"]
        rows.append([len(rows) + 1, name, c.get("max_stable_version") or c["newest_version"], c["recent_downloads"] or 0,
                     "lib", cat, features])
    today = str(datetime.date.today())
    spans = [s for s in list_spans() if s[1] <= len(kept)] if a.extend and kept else []
    if n > len(kept) or not spans:
        spans.append((len(kept) + 1, n, today))
    when = (f" on {today}" if len(spans) == 1 else
            ": " + ", ".join(f"ranks {lo}-{hi} on {d}" for lo, hi, d in spans) +
            " (each part the most downloaded crates the list did not have yet)")
    with open(LIST, "w") as h:
        h.write(f"# The top {n} crates of crates.io by recent downloads (the last 90 days){when}, "
                "then extra.tsv's. Columns: rank, name, version (the latest stable), recent downloads, kind (lib, or "
                "other-platform: listed, not probed; unbuildable: rustc does not build it on x86_64 Linux either, set by hand, `list` "
                "keeps it; the survey finds the proc-macro crates), category (from crates.io's, "
                "see survey.py; may be corrected by hand: `list` keeps it), features (empty: the defaults). "
                "Written by `survey.py list`\n")
        for r in rows:
            h.write("\t".join(map(str, r)) + "\n")
    print(f"{LIST}: {len(rows)} crates ({n} top)")


# ---- lock: one Cargo.lock for every probe ----

def dir_of(r):
    return re.sub(r"[^A-Za-z0-9_-]+", "-", r["id"]).strip("-")


def wasm_profile(row):
    return row["name"] in WASM_CONSUMERS and not row["features"]


def probe_dependency(r):
    fs = [f for f in r["features"].split(",") if f]
    dep = f'"={r["version"]}"'
    if fs:
        on = [f for f in fs if f != "-default"]
        dep = (f'{{ version = "={r["version"]}"' + (", default-features = false" if "-default" in fs else "") +
               (f', features = [{", ".join(chr(34) + f + chr(34) for f in on)}]' if on else "") + " }")
    return f'{r["name"]} = {dep}\n'


def macro_source(row):
    if row.get("kind") == "other-platform" and not row.get("native"):
        return None
    source = NATIVE_MACRO_PROBES / f'{row["name"]}.rs'
    return source if not row["features"] and source.is_file() else None


def probe_manifest(r, member=False, cdylib=False, macro_defaults=None):
    dependencies = probe_dependency(r)
    target = '[lib]\npath = "lib.rs"\n'
    if cdylib:
        target += 'crate-type = ["cdylib"]\n'
    if macro_defaults is not None:
        target = '[[bin]]\nname = "probe-' + dir_of(r) + '"\npath = "main.rs"\n'
        for name, features in MACRO_COMPANIONS.get(r["name"], {}).items():
            dependencies += probe_dependency(macro_defaults[name] | {"features": features})
    return (f'[package]\nname = "probe-{dir_of(r)}"\nversion = "0.0.0"\nedition = "2021"\npublish = false\n\n'
            f'{target}\n[dependencies]\n{dependencies}' + ("" if member else "\n[workspace]\n"))


def read_lock(path):
    """a Cargo.lock's packages: (name, version, source)"""
    return {(p["name"], p["version"], p.get("source")) for p in tomllib.loads(Path(path).read_text()).get("package", [])}


PROBE_IN_ERROR = re.compile(r"package `probe-([A-Za-z0-9_-]+) v0\.0\.0")


def semver_line(v):
    """the versions cargo takes as compatible with v: one per line in a graph"""
    major, minor, patch = (v.split("+")[0].split("-")[0].split(".") + ["0", "0"])[:3]
    return (major,) if major != "0" else ("0", minor) if minor != "0" else ("0", "0", patch)


def lock_layers():
    """the survey's locks: Cargo.lock, then Cargo-2.lock, Cargo-3.lock… for the probes resolved after"""
    out, k = [LOCK], 2
    while os.path.exists(os.path.join(HERE, f"Cargo-{k}.lock")):
        out.append(os.path.join(HERE, f"Cargo-{k}.lock"))
        k += 1
    return out


@functools.lru_cache(maxsize=None)
def lock_probes(path):
    return {k[0][len("probe-"):] for k in read_lock(path) if k[0].startswith("probe-") and not k[2]}


def lock_of(r):
    """the lock a probe was resolved in (Cargo.lock for a probe none of them has)"""
    return next((path for path in lock_layers() if dir_of(r) in lock_probes(path)), LOCK)


def cmd_lock(a):
    """The probes' locks. The probes are resolved as one workspace while they can be, into Cargo.lock. When two pin
    versions that cannot go together (a crate of the list needs a newer version of another than the list pins, or two
    link one native library), the one the lock did not have before goes to a workspace resolved after it, whose lock
    is Cargo-2.lock (and so on). Each probe takes the versions of the lock it is in: the layers are not merged, since
    cargo holds a locked package to the versions of its locked dependencies"""
    work = a.work or os.path.join(tempfile.gettempdir(), "zust-crate-survey")
    catalog = read_list()
    defaults = {r["name"]: r for r in catalog if not r["features"]}
    rows = {dir_of(r): r for r in catalog if probed(r)}
    before = [path for path in lock_layers() if os.path.exists(path)] if not a.fresh else []
    read_lock_before = read_lock(LOCK) if LOCK in before else set()
    pending, unresolved, written = list(rows), [], []
    if before:
        # (a probe new to the lock that pins another version of a package the lock has, compatible with it, would move
        #  that package for every probe that has it: resolved after, the probes locked before keep their versions)
        held = collections.defaultdict(set)
        for name, version, _ in read_lock(LOCK):
            held[name].add(version)
        known = lock_probes(LOCK)
        deferred = [m for m in pending if m not in known and any(
            v != rows[m]["version"] and semver_line(v) == semver_line(rows[m]["version"]) for v in held[rows[m]["name"]])]
        if deferred:
            print(f"lock 1: {', '.join(deferred)} pin other versions of packages locked before; resolved after")
        pending = [m for m in pending if m not in deferred] + deferred
        first = len(pending) - len(deferred)
    else:
        first = len(pending)
    while pending:
        layer = len(written) + 1
        ws = os.path.join(work, f"lock-{layer}")
        # (the versions locked before for this layer's probes: kept where they fit, only the members resolved again)
        prefer = LOCK if layer == 1 else os.path.join(HERE, f"Cargo-{layer}.lock")
        prefer = prefer if prefer in before else None
        members, later = list(pending), []
        if layer == 1:
            members, later = pending[:first], pending[first:]
        while members:
            shutil.rmtree(ws, ignore_errors=True)
            for m in members:
                d = os.path.join(ws, m)
                os.makedirs(d)
                is_macro = macro_source(rows[m]) is not None
                Path(d, "Cargo.toml").write_text(probe_manifest(rows[m], member=True,
                                                                macro_defaults=defaults if is_macro else None))
                Path(d, "main.rs" if is_macro else "lib.rs").write_text("fn main() {}\n" if is_macro else "")
            Path(ws, "Cargo.toml").write_text('[workspace]\nresolver = "2"\nmembers = [\n' +
                                              "".join(f'  "{m}",\n' for m in members) + "]\n")
            if prefer:
                shutil.copy(prefer, os.path.join(ws, "Cargo.lock"))
            code, _, err, _ = sh(["cargo", "update", "--workspace"] if prefer else ["cargo", "generate-lockfile"], cwd=ws)
            if code == 0:
                break
            named = list(dict.fromkeys(n for n in PROBE_IN_ERROR.findall(err) if n in members))
            if not named:
                sys.exit(f"cargo could not resolve the probes:\n{err[-3000:]}")
            if len(named) == 1:
                # (a probe that does not resolve even on its own: in no lock; the survey reports it as fetch-fail)
                unresolved.append(named[0])
                members.remove(named[0])
                continue
            # (the one this layer did not lock before goes, else the last named)
            victim = next((n for n in named if n not in (lock_probes(prefer) if prefer else ())), named[-1])
            print(f"lock {layer}: {victim} conflicts with {', '.join(n for n in named if n != victim)}; resolved after",
                  flush=True)
            members.remove(victim)
            later.append(victim)
        if members:
            path = LOCK if layer == 1 else os.path.join(HERE, f"Cargo-{layer}.lock")
            shutil.copy(os.path.join(ws, "Cargo.lock"), path)
            written.append((path, len(members)))
            if not a.no_fetch:
                # (every source, once: the survey reads them from cargo's cache)
                code, _, err, _ = sh(["cargo", "fetch"], cwd=ws)
                if code != 0:
                    print(f"cargo fetch failed in {ws}:\n{err[-2000:]}")
        pending = later
    if not written:
        sys.exit("cargo could not resolve any probe")
    if LOCK in before:
        moved = {(n, v) for n, v, _ in read_lock_before if not n.startswith("probe-")} - {(n, v) for n, v, _ in read_lock(LOCK)}
        if moved:
            print("warning: versions locked before that Cargo.lock no longer has: " +
                  ", ".join(f"{n} {v}" for n, v in sorted(moved)))
    for path in lock_layers()[len(written):]:
        os.remove(path)
    lock_probes.cache_clear()
    for path, n in written:
        print(f"{path}: {open(path).read().count('[[package]]')} packages for {n} probes")
    if unresolved:
        print("not resolved: " + ", ".join(unresolved))


# ---- run ----

@functools.lru_cache(maxsize=None)
def lines_of(d):
    n = 0
    for dp, dirs, fs in os.walk(d):
        dirs[:] = [x for x in dirs if x not in ("target", ".git")]
        for f in fs:
            if f.endswith(".rs"):
                with open(os.path.join(dp, f), errors="ignore") as h:
                    n += sum(1 for _ in h)
    return n


def graph(meta, include_proc_macros=False):
    """Normal dependencies that zustc compiles for the probe."""
    pk = {p["id"]: p for p in meta["packages"]}
    nodes = {n["id"]: n for n in meta["resolve"]["nodes"]}
    seen, st = [], [meta["resolve"]["root"]]
    while st:
        i = st.pop()
        for d in nodes[i]["deps"]:
            j = d["pkg"]
            if j in seen or not any(k["kind"] is None for k in d["dep_kinds"]):
                continue
            if not include_proc_macros and any("proc-macro" in t["kind"] for t in pk[j]["targets"]):
                continue
            seen.append(j)
            st.append(j)
    return [pk[i] for i in seen]


def lib_name(p):
    t = next((t for t in p["targets"] if set(t["kind"]) & {"lib", "rlib", "dylib", "proc-macro"}), None)
    return (t["name"] if t else p["name"]).replace("-", "_")


REG_PATH = re.compile(r"/[^ :]*?/registry/src/[^/]+/([A-Za-z0-9_.+-]+?)-(\d+\.\d+\.\d+[^/]*)/")


def short(msg, dirs):
    """a message with the package's absolute paths made relative (`src/lib.rs:1:2: ..`)"""
    for d in dirs:
        msg = msg.replace(d + "/", "")
    return REG_PATH.sub(lambda m: f"{m.group(1)}-{m.group(2)}/", msg)


def parse_zago(err, by_lib, dirs):
    """(errors by package id, packages not checked, a fatal error); `error: crate `x`: msg` lines"""
    errs, unchecked, fatal = {}, {}, None
    for line in err.splitlines():
        m = re.match(r"error: crate `([^`]+)`: (.*)", line)
        if m:
            pid = by_lib.get(m.group(1))
            errs.setdefault(pid or m.group(1), []).append(short(m.group(2), [dirs.get(pid, "")]))
            continue
        m = re.match(r"warning: crate `([^`]+)` not checked: its dependency `([^`]+)`", line)
        if m:
            unchecked[by_lib.get(m.group(1), m.group(1))] = m.group(2)
            continue
        if line.startswith("error: ") and not re.match(r"error: \d+ errors? in \d+ crates?", line) and fatal is None and not errs:
            fatal = short(line[len("error: "):], list(dirs.values()))
    return errs, unchecked, fatal


def compare_tests(cargo_out, zago_out, zago_err="", listed=""):
    """Compare test names and outcomes as multisets, including names repeated in separate targets."""
    pattern = re.compile(r"^test (\S+)(?: - should panic)? \.\.\. (ok|FAILED|ignored)", re.M)
    c = collections.Counter(pattern.findall(cargo_out))
    if "Summary [" in zago_err:
        z = collections.Counter((name, status) for (_, name), status in zago_outcomes(zago_err, listed).items())
    else:
        z = collections.Counter(pattern.findall(zago_out))
    same = sum((c & z).values())
    counts = {status: sum(n for (_, outcome), n in c.items() if outcome == status) for status in ("ok", "FAILED", "ignored")}
    return counts, same, sum((c - z).values()) + sum((z - c).values())


def feature_flags(features):
    """a row's features as cargo's (and zago's) flags"""
    fs = [f for f in features.split(",") if f]
    on = [f for f in fs if f != "-default"]
    return (["--no-default-features"] if "-default" in fs else []) + (["--features", ",".join(on)] if on else [])


def run_tests(r, src_dir, work, jobs):
    """the crate's own tests from its crates.io package, copied to the work directory: cargo test against zago test,
    with the row's features"""
    d = os.path.join(work, "tests", dir_of(r))
    shutil.rmtree(d, ignore_errors=True)
    try:
        shutil.copytree(src_dir, d, ignore=shutil.ignore_patterns("target", ".git"))
        # (the package's Cargo.toml is crates.io's normalized one; a [workspace] of its own keeps it out of any parent)
        toml = open(os.path.join(d, "Cargo.toml")).read()
        if "[workspace]" not in toml:
            open(os.path.join(d, "Cargo.toml"), "a").write("\n[workspace]\n")
        args = ["test", "--no-fail-fast", "-j", str(jobs), "--lib", "--bins", "--tests", *feature_flags(r["features"])]
        cargo_env = {"CARGO_TERM_COLOR": "never", "CARGO_TARGET_DIR": os.path.join(d, "target-cargo")}
        code, cout, cerr, _ = sh(["cargo", *args], cwd=d, env=cargo_env)
        if code is None or "test result" not in cout:
            return {"tests": "cargo-fails", "tests_note": (cerr.strip().splitlines() or [""])[-1][:200]}
        zago_env = {"CARGO_TERM_COLOR": "never", "CARGO_TARGET_DIR": os.path.join(d, "target-zago")}
        code, zout, zerr, _ = sh([ZAGO, *args], cwd=d, env=zago_env)
        has_summary = "Summary [" in zerr
        listed = ""
        if has_summary and re.search(r"^\s*Summary \[[^\n]*\] [^\n]*, [1-9]\d* skipped\b", zerr, re.M):
            list_code, listed, list_err, _ = sh([ZAGO, *args, "--", "--list"], cwd=d, env=zago_env)
            if list_code != 0:
                code, zerr = None, list_err
        counts, same, differ = compare_tests(cout, zout, zerr, listed)
        total = sum(counts.values())
        if total == 0:
            return {"tests": "none"}
        if code is None or not (has_summary or "test result" in zout):
            first = next((l for l in zerr.splitlines() if l.startswith("error")), (zerr.strip().splitlines() or [""])[-1])
            return {"tests": "zago-fails", "tests_total": total, "tests_note": short(first, [src_dir])[:300]}
        return {"tests": "match" if differ == 0 else "differ", "tests_total": total, "tests_same": same}
    finally:
        # (the copy and both target directories, whatever happened)
        shutil.rmtree(d, ignore_errors=True)


def probe(r, work, jobs, tests):
    t0 = time.time()
    wasm = wasm_profile(r)
    name = r["name"]
    d = Path(work) / "probes" / (f"wasm32-{name}" if wasm else dir_of(r))
    shutil.rmtree(d, ignore_errors=True)
    d.mkdir(parents=True)
    fixture = macro_source(r)
    defaults = {entry["name"]: entry for entry in read_list() if not entry["features"]} if fixture else None
    (d / "Cargo.toml").write_text(probe_manifest(r, cdylib=wasm and name != "js-sys",
                                                macro_defaults=defaults))
    source = d / "lib.rs"
    if fixture:
        shutil.copy(fixture, d / "main.rs")
    elif wasm and name == "wit-bindgen":
        shutil.copy(Path(HERE) / "wit_bindgen_guest.rs", source)
    elif wasm and name == "wasm-bindgen":
        source.write_text('use wasm_bindgen::prelude::*;\n#[wasm_bindgen]\n'
                          'pub fn increment(value: u32) -> u32 { value + 1 }\n')
    elif wasm:
        source.write_text('pub fn string_len(value: &js_sys::JsString) -> u32 { value.length() }\n')
    else:
        source.write_text(LINUX_CONSUMERS.get(name, ""))
    shutil.copy(lock_of(r), d / "Cargo.lock")
    out = base(r, status=None, graph=0, lines=0, seconds=0)
    packages = {}
    try:
        probe_in(r, d, work, min(2, jobs) if wasm else jobs, tests and not wasm, out, packages)
        if wasm and name == "wit-bindgen" and out["status"] == "builds":
            module = d / "target" / "zust" / WASM_TARGET / "debug" / "probe_wit_bindgen.wasm"
            code, _, err, _ = sh(["node", str(Path(HERE) / "wit_bindgen_guest.mjs"), str(module)], cwd=d)
            (d / "run.log").write_text(err)
            if code != 0:
                first = next((line for line in err.splitlines() if "Error" in line), err.strip())
                out.update(status="timeout" if code is None else "runtime-fail",
                           first_error=first[:300])
    finally:
        # (what zago compiled is not kept; the logs are)
        shutil.rmtree(d / "target", ignore_errors=True)
        out["seconds"] = round(time.time() - t0, 1)
    return out, packages

def build_script_flags(row):
    return ["--build-script-compiler", "zustc"] if row.get("zustc_scripts") else []


def probe_macro_consumer(r, d, jobs, out, worker):
    """Build and run a consumer, returning the full diagnostic if the compiler panics."""
    target_dir = d / "target"
    code, _, err, _ = sh([ZAGO, "build", "--offline", "--locked", "--time", "--proc-macro-compiler", "zustc",
                          *build_script_flags(r), "-j", str(jobs)], cwd=d, env={"CARGO_TARGET_DIR": str(target_dir)},
                         timeout=r.get("limit", TIMEOUT))
    (d / "build.log").write_text(err)
    if panic := panic_of(code, err):
        diagnostic = short(panic, [str(d)])
        out.update(status="panic", first_error=diagnostic[:300], errors=1)
        return diagnostic
    if code != 0:
        first = next((line for line in err.splitlines() if line.startswith("error")),
                     (err.strip().splitlines() or [f"zago build exited with {code}"])[-1])
        out.update(status="timeout" if code is None else "build-fail", first_error=short(first, [str(d)])[:300])
        return
    if not any(f"proc-macro worker {worker} {action}:" in err
               for action in ("built by zustc", "reused", "from the store")):
        out.update(status="build-fail", first_error=f"zago did not report a native zustc worker for {worker}")
        return
    exe = target_dir / "zust" / "debug" / f"probe-{dir_of(r)}"
    code, stdout, err, _ = sh([str(exe)], cwd=d)
    (d / "run.log").write_text(stdout + err)
    if code == 0:
        out["status"] = "builds"
    else:
        first = (err.strip() or stdout.strip() or f"consumer exited with {code}").splitlines()[0]
        out.update(status="timeout" if code is None else "runtime-fail", first_error=first[:300])


def probe_flags(row, target, jobs):
    flags = ["-j", str(jobs)]
    if target == WASM_TARGET:
        flags += ["--offline", "--locked", "--target", target]
    if row.get("native"):
        flags += ["--proc-macro-compiler", "zustc", "--time", *build_script_flags(row)]
    elif target == WASM_TARGET:
        flags += ["--proc-macro-compiler", "rustc"]
    return flags


def probe_in(r, d, work, jobs, tests, out, packages):
    name = r["name"]
    # (cargo drops what this probe does not use from the shared lock, and keeps the versions)
    target = out.get("target", TARGET)
    code, meta, err, _ = sh(["cargo", "metadata", "--format-version", "1", "--filter-platform", target], cwd=d)
    if code != 0:
        out.update(status="fetch-fail", first_error=(err.strip().splitlines() or [""])[-1][:300])
        return
    meta = json.loads(meta)
    top = next(p for p in meta["packages"] if p["name"] == name and p["version"] == r["version"] and p["source"])
    src_dir = os.path.dirname(top["manifest_path"])
    out["lines"] = lines_of(os.path.join(src_dir, "src")) or lines_of(src_dir)
    out["build_rs"] = any("custom-build" in t["kind"] for t in top["targets"])
    worker = next((t["name"] for t in top["targets"] if "proc-macro" in t["kind"]), None)
    if out.get("probe") == "native-proc-macro":
        if not worker:
            out.update(status="survey-error", first_error=f"{name} has no proc-macro target")
            return
        out["graph"] = len(graph(meta, include_proc_macros=True))
        if diagnostic := probe_macro_consumer(r, d, jobs, out, worker.replace("-", "_")):
            packages[f'{name} {r["version"]}'] = dict(name=name, version=r["version"], lines=out["lines"],
                                                      errors=[diagnostic], unchecked=None)
        return
    if worker:
        out.update(kind="proc-macro", status="skipped")
        return
    if not any(k in ("lib", "rlib", "dylib") for t in top["targets"] for k in t["kind"]):
        # (a program: cargo ignores a dependency without a library, so a probe of it would build nothing of it)
        out.update(kind="bin", status="skipped", first_error="no library target")
        return
    pkgs = graph(meta)
    out["graph"] = len(pkgs)
    by_lib = {lib_name(p): p["id"] for p in pkgs}
    dirs = {p["id"]: os.path.dirname(p["manifest_path"]) for p in pkgs}
    key = lambda p: f'{p["name"]} {p["version"]}'
    for p in pkgs:
        packages[key(p)] = dict(name=p["name"], version=p["version"], errors=None, unchecked=None,
                                lines=lines_of(os.path.join(dirs[p["id"]], "src")) or lines_of(dirs[p["id"]]))
    env = {"CARGO_TARGET_DIR": os.path.join(d, "target")}
    flags = probe_flags(r, target, jobs)
    code, _, err, _ = sh([ZAGO, "check", *flags], cwd=d, env=env, timeout=r.get("limit", TIMEOUT))
    (Path(d) / "check.log").write_text(err)
    if code is None:
        out.update(status="timeout", first_error="zago check: " + err)
        return
    errs, unchecked, fatal = parse_zago(err, by_lib, dirs)
    # (a panic with no errors parsed: its own status and error, counted with the crate's errors, not a clean check)
    pm = panic_of(code, err)
    if pm and not any(errs.values()):
        out.update(status="panic", first_error=pm[:300], errors=1)
        for p in pkgs:
            packages[key(p)]["errors"] = [pm] if p["id"] == top["id"] else None
        return
    if fatal and code != 0:
        out.update(status="graph-fail", first_error=fatal[:300])
        return
    for p in pkgs:
        e = errs.get(p["id"], [])
        packages[key(p)]["errors"] = None if p["id"] in unchecked else e
        if p["id"] in unchecked:
            packages[key(p)]["unchecked"] = unchecked[p["id"]]
    own = errs.get(top["id"], [])
    bad = [key(p) for p in pkgs if p["id"] != top["id"] and (errs.get(p["id"]))]
    out["errors"] = len(own)
    out["blocked_by"] = bad
    if own:
        out.update(status="errors", first_error=own[0][:300])
    elif bad or top["id"] in unchecked:
        first = (f'{bad[0]}: {errs[next(p["id"] for p in pkgs if key(p) == bad[0])][0]}' if bad else
                 f'not checked: its dependency `{unchecked[top["id"]]}` could not be read or expanded')
        out.update(status="blocked", first_error=first[:300])
    elif code != 0:
        first = next((f"{lib}: {messages[0]}" for lib, messages in errs.items() if messages), None)
        if first is None:
            first = (err.strip().splitlines() or [f"zago check exited with {code}"])[-1]
        out.update(status="graph-fail", first_error=first[:300])
    else:
        code, _, err, _ = sh([ZAGO, "build", *flags], cwd=d, env=env, timeout=r.get("limit", TIMEOUT))
        (Path(d) / "build.log").write_text(err)
        if code == 0:
            out["status"] = "builds"
            if tests:
                out.update(run_tests(out, src_dir, work, jobs))
        elif code is None:
            out.update(status="timeout", first_error="zago build: " + err)
        elif panic_of(code, err) and not any(parse_zago(err, by_lib, dirs)[0].values()):
            pm = panic_of(code, err)
            out.update(status="panic", first_error=pm[:300], errors=1)
            packages[key(top)]["errors"] = (packages[key(top)].get("errors") or []) + [pm]
        else:
            berrs, _, bfatal = parse_zago(err, by_lib, dirs)
            first = next(((pid, e[0]) for pid, e in berrs.items() if e), None)
            out["status"] = "build-fail"
            if first:
                pid, msg = first
                who = next((key(p) for p in pkgs if p["id"] == pid), str(pid))
                out["first_error"] = (msg if pid == top["id"] else f"{who}: {msg}")[:300]
                packages.get(who, {})["build_error"] = msg[:300]
            else:
                out["first_error"] = (bfatal or (err.strip().splitlines() or [""])[-1])[:300]


def merge_package(packages, k, v):
    """one package seen by several probes, maybe with other features: every error any of them reports (sorted, so the
    order the probes finish in does not matter); not checked only if no probe checked it"""
    cur = packages.get(k)
    if cur is None:
        packages[k] = dict(v, errors=None if v.get("errors") is None else sorted(set(v["errors"])))
        return
    if v.get("errors") is not None:
        cur["errors"] = sorted(set(cur.get("errors") or []) | set(v["errors"]))
        cur["unchecked"] = None
    if v.get("build_error") and not cur.get("build_error"):
        cur["build_error"] = v["build_error"]


def base(r, **kw):
    """a crate's row of results.json, before or without its probe"""
    out = dict(id=r["id"], name=r["name"], version=r["version"], rank=r["rank"], downloads=r["downloads"], kind=r["kind"],
               category=r["category"], features=r["features"], status="skipped", errors=0, first_error="",
               blocked_by=[])
    if wasm_profile(r):
        out.update(kind="lib", target=WASM_TARGET)
    elif macro_source(r):
        out.update(kind="proc-macro", target=TARGET, probe="native-proc-macro")
    elif r["name"] in LINUX_CONSUMERS:
        out["target"] = TARGET
    return out | kw


def run_probes(rows, work, parallel, tests):
    crates, packages = {}, {}
    todo = []
    top, protected = ratchet.load(PASSING) if PASSING.exists() else (0, set())
    for r in rows:
        if not probed(r) and not r.get("native"):
            crates[r["id"]] = base(r)
        elif r["rank"] <= top or ratchet.profile(r) in protected:
            todo.append(r)
        else:
            todo.append(r | {"limit": MEASURE_TIMEOUT})
    jobs = max(1, (os.cpu_count() or 2) // parallel)
    t0 = time.time()
    # (the largest graphs first, as far as the last run knows them: the run ends sooner)
    last = json.loads(Path(RESULTS).read_text())["crates"] if os.path.exists(RESULTS) else {}
    todo.sort(key=lambda r: -(last.get(r["id"], {}).get("seconds") or 0))
    with concurrent.futures.ThreadPoolExecutor(parallel) as ex:
        futs = {ex.submit(probe, r, work, jobs, tests): r for r in todo}
        for f in concurrent.futures.as_completed(futs):
            r = futs[f]
            try:
                c, p = f.result()
            except Exception as e:  # (one crate's surprise is that crate's result, not the run's end)
                c, p = base(r, status="survey-error", first_error=f"survey.py: {e!r}"[:300]), {}
            crates[c["id"]] = c
            for k, v in p.items():
                merge_package(packages, k, v)
            print(f'{c["rank"]:4} {c["id"][:28]:28} {c["status"]:10} {c["errors"]:3} {c.get("tests", "")[:11]:11} '
                  f'{c["first_error"][:90]}', flush=True)
    return crates, packages, round(time.time() - t0)


def survey_work(path):
    if not os.path.exists(ZAGO):
        sys.exit(f"{ZAGO} is missing: cargo build --release -p zustc -p zago first")
    # Probe commands run from their own directories and receive generated target paths.
    work = os.path.abspath(path or os.path.join(tempfile.gettempdir(), "zust-crate-survey"))
    os.makedirs(work, exist_ok=True)
    return work


def verify_proc_macro_consumers(rows, work):
    """Exercise the remaining catalog proc macros and representative uses of Syn and Quote."""
    features = {"async-trait": "", "quote": "", "strum": "derive", "strum_macros": "", "syn": "full",
                "time": "macros", "time-macros": ""}
    defaults = {r["name"]: r for r in rows if not r["features"]}
    missing = features.keys() - defaults.keys()
    if missing:
        sys.exit("Proc macro consumer dependencies missing from crates.tsv: " + ", ".join(sorted(missing)))
    dependencies = "".join(probe_dependency(defaults[name] | {"features": selected}) for name, selected in features.items())

    with tempfile.TemporaryDirectory(prefix="proc-macro-consumers-", dir=work) as scratch:
        package = Path(scratch)
        (package / "src").mkdir()
        shutil.copy(Path(HERE) / "proc_macro_consumers.rs", package / "src/main.rs")
        shutil.copy(LOCK, package / "Cargo.lock")
        (package / "Cargo.toml").write_text(
            '[package]\nname = "survey-proc-macro-consumers"\nversion = "0.0.0"\nedition = "2021"\npublish = false\n\n'
            f'[dependencies]\n{dependencies}\n[workspace]\n')
        code, _, err, _ = sh(["cargo", "metadata", "--format-version", "1", "--filter-platform", TARGET], cwd=package)
        if code != 0:
            sys.exit(f"Proc macro consumer dependency resolution failed:\n{err}")
        code, out, err, _ = sh([ZAGO, "run", "--locked", "--proc-macro-compiler", "zustc"],
                               cwd=package, env={"CARGO_TARGET_DIR": str(package / "target")})
        if code != 0:
            sys.exit(f"Proc macro consumers failed (exit {code}):\n{out}{err}")
    print("Macro consumers: async-trait, quote, strum_macros, syn, time-macros passed.")


def verify_wasm_consumer(rows, work, name):
    """Require the default Wasm profile until the survey adds it to the baseline."""
    row = next((row for row in rows if row["name"] == name and wasm_profile(row)), None)
    if row is None:
        sys.exit(f"Protected {WASM_TARGET} {name} profile missing from crates.tsv")
    result, _ = probe(row, work, 2, False)
    if result["status"] != "builds":
        sys.exit(f"Wasm {name} {result['status']}: {result['first_error']}")
    print(f"Wasm consumer: {name} {row['version']} builds for {WASM_TARGET}.")


def cmd_native(a):
    """Check every rank, including host builds of platform-specific libraries."""
    native = {"native": True, "zustc_scripts": a.zustc_scripts}
    rows = [r | native for r in read_list() if r["rank"] <= a.top]
    if (not 0 < a.top <= n_top() or sorted(r["rank"] for r in rows) != list(range(1, a.top + 1))
            or len({dir_of(r) for r in rows}) != a.top):
        sys.exit("Expected one distinct probe per requested rank")
    work = survey_work(a.work)
    crates, _, _ = run_probes(rows, work, a.parallel, False)
    failures = [r["id"] for r in rows if crates.get(r["id"], {}).get("status") != "builds"]
    mode = "Native proc macros and build scripts" if a.zustc_scripts else "Native proc macros"
    print(f"{mode}: {a.top - len(failures)}/{a.top} builds. Logs in {work}/probes")
    if failures:
        sys.exit("Failed or skipped: " + ", ".join(failures))


def cmd_verify(a):
    top, required = ratchet.load(PASSING)
    if a.base is not None:
        base_top, base = ratchet.load(a.base)
        dropped = base - required
        if dropped:
            sys.exit("Previously protected profiles removed from passing.txt: " + ", ".join(sorted(dropped)))
        if top < base_top:
            sys.exit(f"The required tier of passing.txt went down from the top {base_top} to the top {top}")
    if not required:
        sys.exit("No crate profiles are protected by passing.txt")
    if top and top > n_top():
        sys.exit(f"passing.txt requires the top {top} crates; crates.tsv lists the top {n_top()}")
    catalog = read_list()
    # (the protected profiles, and every profile of the required tier the survey would probe: one that turns out to be
    #  a proc macro without a consumer probe is skipped, as in the survey)
    rows = [r for r in catalog if ratchet.profile(r) in required or
            (r["rank"] <= top and probed(r))]
    missing = required - {ratchet.profile(r) for r in rows}
    if missing:
        sys.exit("Protected profiles missing from crates.tsv: " + ", ".join(sorted(missing)))
    for key, label in [(ratchet.profile, "profile"), (dir_of, "probe directory")]:
        duplicates = sorted(value for value, count in collections.Counter(map(key, rows)).items() if count > 1)
        if duplicates:
            sys.exit(f"Duplicate protected {label} in crates.tsv: " + ", ".join(duplicates))
    work = survey_work(a.work)
    crates, _, _ = run_probes(rows, work, a.parallel, False)
    if not ratchet.report(required, crates, top):
        raise SystemExit(1)
    verify_proc_macro_consumers(catalog, work)
    for name in WASM_CONSUMERS:
        if name not in required:
            verify_wasm_consumer(catalog, work, name)


def cmd_run(a):
    work = survey_work(a.work)
    rows = read_list()
    if a.names:
        rows = [r for r in rows if r["name"] in a.names or r["id"] in a.names]
    old = json.load(open(RESULTS)) if a.names and os.path.exists(RESULTS) else None
    crates, packages, seconds = run_probes(rows, work, a.parallel, a.tests)
    if old:
        old["crates"].update(crates)
        old["packages"].update(packages)
        crates, packages = old["crates"], old["packages"]
    res = dict(date=datetime.datetime.now(datetime.timezone.utc).strftime("%Y-%m-%d %H:%M UTC"), commit=a.commit or git_head(),
               seconds=seconds, top=n_top(), categories=CATEGORIES,
               crates=dict(sorted(crates.items(), key=lambda kv: kv[1]["rank"])),
               packages=dict(sorted(packages.items())), tests=a.tests or bool(old and old.get("tests")))
    save(res, write_report(res, a.history))


def git_head():
    r = subprocess.run(["git", "rev-parse", "--short", "HEAD"], cwd=ROOT, capture_output=True, text=True)
    return r.stdout.strip()


# ---- report ----

def kind_of(msg):
    """an error's kind: its text without the place, names and numbers (`no method `…` on type `…``)"""
    # (a panic's envelope first, `zago panicked at crates/x.rs:12:5: msg`: its kind is the message's, wherever it was)
    m = re.sub(r"^zago panicked at .*?\.rs:\d+:\d+(: |$)", "zago panicked: ", msg)
    m = re.sub(r"^[^ ]*?\.rs:\d+:\d+: ", "", m)
    m = re.sub(r"^in [a-z]+ `[^`]*`: ", "", m)
    m = re.sub(r"`[^`]*`", "`…`", m)
    m = re.sub(r"\b\d+\b", "N", m)
    m = re.sub(r"\(found [^)]*\)", "(found …)", m)
    return m.strip()[:120]


def summarize(res):
    C = [c for c in res["crates"].values() if c["kind"] == "lib" or c.get("probe") == "native-proc-macro"]
    P = res["packages"]
    dl = sum(c["downloads"] for c in C) or 1
    count = {s: [c for c in C if c["status"] == s] for s in STATUSES}
    with_err = {k: v for k, v in P.items() if v.get("errors")}
    return dict(C=C, P=P, dl=dl, count=count, with_err=with_err,
                n_err=sum(len(v["errors"]) for v in with_err.values()),
                builds=len(count["builds"]), builds_dl=sum(c["downloads"] for c in count["builds"]))


def priorities(res):
    """for each package with errors: the surveyed crates that need it, and those it alone keeps from building"""
    s = summarize(res)
    rows = []
    for k, v in s["with_err"].items():
        need = [c for c in s["C"] if c["status"] in ("errors", "blocked") and
                (f'{c["name"]} {c["version"]}' == k or k in c["blocked_by"])]
        alone = [c for c in need if (c["blocked_by"] == [k] and c["errors"] == 0) or
                 (f'{c["name"]} {c["version"]}' == k and not c["blocked_by"])]
        rows.append(dict(package=k, errors=len(v["errors"]), lines=v.get("lines", 0), need=need, alone=alone,
                         first=v["errors"][0]))
    rows.sort(key=lambda r: (-sum(c["downloads"] for c in r["alone"]), -len(r["need"]), r["errors"], r["package"]))
    return rows


def kinds(res):
    s = summarize(res)
    K = {}
    for k, v in s["with_err"].items():
        for e in v["errors"]:
            g = K.setdefault(kind_of(e), dict(errors=0, packages=set(), example=f"{k}: {e}"))
            g["errors"] += 1
            g["packages"].add(k)
    return sorted(K.items(), key=lambda kv: (-len(kv[1]["packages"]), -kv[1]["errors"], kv[0]))


MISSING = re.compile(r"cannot find (type|trait|value|derive macro|associated type|macro|function) `([^`]+)`")


@functools.lru_cache(maxsize=None)
def package_dir(key):
    """a package's sources, `name version`, in cargo's registry (None when they are not there)"""
    name, version = key.split(" ")
    for d in glob.glob(os.path.join(os.environ.get("CARGO_HOME") or os.path.expanduser("~/.cargo"), "registry/src/*", f"{name}-{version}")):
        return d
    return None


@functools.lru_cache(maxsize=None)
def defines(key, name):
    """whether the package's own code defines the name (zustc's mangled `a__b` names are its own items); None: its
    sources are not there"""
    if "__" in name.strip("_"):
        return True
    d = package_dir(key)
    if d is None:
        return None
    # (a keyword that starts an item: not the lifetime `&'static Location` (log) nor the pointer `*const RawWaker`
    #  (futures-task), whose name is std's)
    pat = re.compile(rf"(?<![\w'*])(struct|enum|union|type|trait|const|static|fn|mod|macro_rules!)\s+{re.escape(name)}\b")
    for dp, dirs, fs in os.walk(d):
        dirs[:] = [x for x in dirs if x not in ("target", ".git", "tests", "benches", "examples")]
        for f in fs:
            if f.endswith(".rs"):
                with open(os.path.join(dp, f), errors="ignore") as h:
                    if pat.search(h.read()):
                        return True
    return False


def missing(res):
    """the names zustc cannot find: std's (the prelude lacks them) and the crates' own (resolution lost them;
    zustc's names for a crate's items have `__` in them)"""
    M = {}
    for k, v in summarize(res)["with_err"].items():
        for e in v["errors"]:
            m = MISSING.search(e)
            if m:
                g = M.setdefault((m.group(1), m.group(2)), set())
                g.add(k)
    # (without the packages' sources (a report from results.json alone) a name keeps the class the run gave it)
    known = {(m["what"], m["name"]): m.get("own") for m in res.get("missing") or []}
    rows = []
    for (w, n), ps in M.items():
        found = [defines(p, n) for p in ps]
        own = True if any(found) else (False if all(f is False for f in found) else known.get((w, n)))
        rows.append(dict(what=w, name=n, packages=sorted(ps), own=own))
    rows.sort(key=lambda r: (-len(r["packages"]), r["name"]))
    return rows


def graph_reasons(res):
    """why zago cannot plan the graphs it cannot: by message without names"""
    G = {}
    for c in summarize(res)["count"]["graph-fail"]:
        k = re.sub(r"`[^`]*`", "`…`", c["first_error"])
        G.setdefault(k, []).append(c)
    return sorted(G.items(), key=lambda kv: (-len(kv[1]), kv[0]))


ISSUES = os.path.join(HERE, "issues.tsv")


@functools.lru_cache(maxsize=None)
def issue_rules():
    """issues.tsv: (regex, open issue or None, closed issue or None, the fix's name), in order. The issue column is
    `N` for an open tracking issue, `(N)` for a closed one kept for the record, or empty"""
    rows = []
    if os.path.exists(ISSUES):
        for line in open(ISSUES):
            if line.startswith("#") or not line.strip():
                continue
            pat, num, title = line.rstrip("\n").split("\t")
            m = re.fullmatch(r"\s*(?:(\d+)|\((\d+)\))?\s*", num)
            if not m:
                raise ValueError(f"issues.tsv: the issue column is N, (N) or empty, not {num!r} ({title})")
            rows.append((re.compile(pat), int(m[1]) if m[1] else None, int(m[2]) if m[2] else None, title))
    return tuple(rows)


# (the fixes of names zustc cannot find, when no issues.tsv row matches: their issues, both closed)
PRELUDE_ISSUE, OWN_ITEM_ISSUE = 250, 254


def owner_of(pkg, what, name, known):
    """whether the package defines the name zustc cannot find (each package on its own: one that defines `Error`
    does not make another's missing `Error` its own); without its sources, the class a run gave the name"""
    d = defines(pkg, name) if pkg else None
    return known.get((what, name)) if d is None else d


def fix_of(msg, pkg, known):
    """an error's fix: (its name, its open issue or None, its closed issue or None). `pkg`: the package the error is
    in (`name version`, or None); `known`: the classes results.json kept of the names zustc cannot find"""
    for pat, num, closed, title in issue_rules():
        if pat.search(msg):
            return title, num, closed
    m = MISSING.search(msg)
    if m:
        o = owner_of(pkg, m.group(1), m.group(2), known)
        if o is False:
            return f"prelude: {m.group(1)} `{m.group(2)}`", None, PRELUDE_ISSUE
        if o is True:
            return "a crate's own item zustc cannot find (resolution, cfg, a macro's output)", None, OWN_ITEM_ISSUE
    return kind_of(msg), None, None


def issue_cell(g, link=None, none="—"):
    """a fix's issue for a report: `#N` (a link with `link`, the issues' URL) for its open issue; for a closed one,
    `none` and `(closed #N)`: no issue tracks the fix now"""
    ref = lambda n: f"[#{n}]({link}{n})" if link else f"#{n}"
    if g["issue"]:
        return ref(g["issue"])
    return f"{none} (closed {ref(g['closed'])})" if g.get("closed") else none


# (a build's first error: `name version: ` when it is a dependency's, then zago's `crate`: name or probe, a path)
BUILD_ENVELOPE = re.compile(r"^(?:(?P<pkg>[\w.+-]+ \d[^ :]*): )?(?:[\w.+-]+: (?=\S+\.rs:\d+:\d+: ))?")


def fixes(res):
    """What to fix, by importance. Each surveyed crate that does not build needs a set of fixes: those of every error
    in its graph (its own and its dependencies'), or of why zago cannot plan or build it. Its downloads are shared
    equally among them, and a fix's score is the sum of its shares: what it holds back, as far as zustc shows. A crate
    that needs one fix only is *alone* for it: fixing it makes the crate check (or plan, or build), until the next error
    shows"""
    s = summarize(res)
    known = {(m["what"], m["name"]): m.get("own") for m in res.get("missing") or []}
    F = {}

    def entry(key, num, closed, example):
        return F.setdefault(key, dict(fix=key, issue=num, closed=closed, score=0.0, crates=[], alone=[], packages=set(),
                                      errors=0, example=example))
    pkg_fixes = {}
    for k, v in s["with_err"].items():
        for e in v["errors"]:
            key, num, closed = fix_of(e, k, known)
            g = entry(key, num, closed, f"{k}: {e}")
            g["packages"].add(k)
            g["errors"] += 1
            pkg_fixes.setdefault(k, set()).add(key)
    for c in sorted(s["C"], key=lambda c: c["rank"]):
        need = set()
        package = f'{c["name"]} {c["version"]}'
        # Older reports kept native panics only on the profile row.
        native_panic = (c["status"] == "panic" and c.get("probe") == "native-proc-macro"
                        and not any(e.startswith(c["first_error"]) for e in s["with_err"].get(package, {}).get("errors", [])))
        if native_panic or c["status"] in ("graph-fail", "build-fail", "runtime-fail", "timeout"):
            # (the message without its envelope: the dependency's name, zago's probe name, so that one error in
            #  several probes is one fix; the package it names, or the crate's own, for the name's class)
            m = BUILD_ENVELOPE.match(c["first_error"])
            msg = c["first_error"][m.end():]
            pkg = m.group("pkg") or package
            key, num, closed = fix_of(msg, pkg, known)
            if num is None and closed is None and c["status"] == "build-fail":
                key = "build: " + key
            g = entry(key, num, closed, f'{c["id"]}: {c["first_error"]}')
            g["packages"].add(package)
            g["errors"] += 1
            need.add(key)
        elif c["status"] in ("errors", "blocked", "panic"):
            for p in [package, *(c.get("blocked_by") or [])]:
                need |= pkg_fixes.get(p, set())
        for key in need:
            F[key]["score"] += c["downloads"] / len(need)
            F[key]["crates"].append(c["id"])
            if len(need) == 1:
                F[key]["alone"].append(c["id"])
    rows = sorted(F.values(), key=lambda g: (-g["score"], -len(g["packages"]), g["fix"]))
    for g in rows:
        g["packages"] = sorted(g["packages"])
        g["share"] = round(100 * g["score"] / s["dl"], 2)
        g["score"] = round(g["score"])
    return rows



@functools.lru_cache(maxsize=None)
def lock_graph():
    """every locked package's dependencies, all the lock layers together: "name version" -> {"name version"}"""
    deps = {}
    for path in lock_layers():
        if not os.path.exists(path):
            continue
        pk = tomllib.loads(Path(path).read_text()).get("package", [])
        ver = {}
        for p in pk:
            ver.setdefault(p["name"], p["version"])
        for p in pk:
            ds = deps.setdefault(f'{p["name"]} {p["version"]}', set())
            for d in p.get("dependencies", []):
                n, *v = d.split(" ")
                ds.add(f"{n} {v[0] if v else ver.get(n, '?')}")
    return deps


def needs(res):
    """what each surveyed crate that does not build waits on: the packages with errors its graph has (its own
    first), or, for a crate zago cannot plan, build or finish, the crate itself with why"""
    s = summarize(res)
    out = {}
    for c in s["C"]:
        if c["status"] == "builds":
            continue
        own = f'{c["name"]} {c["version"]}'
        u = [p for p in [own, *(c.get("blocked_by") or [])] if p in s["with_err"]]
        out[c["id"]] = u or [f'{c["id"]} ({c["status"]})']
    return out


def unit_info(res, u):
    """a unit of work of needs(): its error count (None for a crate zago cannot plan or build) and first error"""
    v = summarize(res)["with_err"].get(u)
    if v:
        return len(v["errors"]), v["errors"][0]
    c = res["crates"].get(u.split(" (")[0], {})
    return None, c.get("first_error", "")


def under(res, nd=None):
    """for each package with errors: the packages with errors under it, the ones it waits on. From the locks' graph
    (every layer's), kept only when each surveyed crate that needs the package needs them too: a lock holds every
    feature's dependencies, and an optional one of another graph is not under it"""
    nd = needs(res) if nd is None else nd
    deps = lock_graph()
    E = set(summarize(res)["with_err"])
    users = {}
    for i, u in nd.items():
        for p in u:
            users.setdefault(p, []).append(i)

    @functools.lru_cache(maxsize=None)
    def closure(k):
        out, todo = set(), list(deps.get(k, ()))
        while todo:
            d = todo.pop()
            if d not in out:
                out.add(d)
                todo += deps.get(d, ())
        return frozenset(out)
    return {p: sorted(q for q in closure(p) & E if q != p and users.get(p) and all(q in nd[i] for i in users[p]))
            for p in E}


def dependencies(res):
    """the packages with errors that hold back other surveyed crates than their own, the most first. *under*: the
    packages with errors under it; *holds back*: the surveyed crates whose graph has it, other than itself; *builds
    with what is under it*: the surveyed crates that build once it and the packages under it check, as far as zustc
    shows"""
    s = summarize(res)
    nd = needs(res)
    U = under(res, nd)
    rank = {c["id"]: c["rank"] for c in s["C"]}
    pkg = {c["id"]: f'{c["name"]} {c["version"]}' for c in s["C"]}
    rows = []
    for p, us in U.items():
        held = sorted((i for i, u in nd.items() if p in u and pkg[i] != p), key=lambda i: rank[i])
        if not held:
            continue
        stack = {p, *us}
        built = sorted((i for i, u in nd.items() if set(u) <= stack), key=lambda i: rank[i])
        rows.append(dict(package=p, errors=len(s["with_err"][p]["errors"]), first=s["with_err"][p]["errors"][0],
                         under=us, holds_back=held, builds_with_under=built))
    rows.sort(key=lambda r: (-len(r["holds_back"]), -len(r["builds_with_under"]), len(r["under"]), r["package"]))
    return rows


def next_tier(rt):
    """the ranks of the next tier: (after the required one, its last)"""
    lo = max(rt["top"], rt["next"])
    return lo, tiers_after(rt)[0] if lo < rt["listed"] else lo


def tiers_after(rt):
    """the last ranks of the tiers after the required one, as rank_tiers() cuts them"""
    out, hi = [], max(rt["top"], rt["next"])
    while hi < rt["listed"]:
        hi = min((hi // rt["step"] + 1) * rt["step"], rt["listed"])
        out.append(hi)
    return out


def tier_plan(res, lo, hi):
    """the measured crates of ranks lo+1 to hi that do not build, in an order to fix them: each step takes the crate
    with the fewest packages left to fix (then the one whose packages the most of the others need, then the fewest
    errors, then by rank) and fixes them; the crates whose packages are all fixed then build"""
    nd = needs(res)
    rank = {c["id"]: c["rank"] for c in summarize(res)["C"]}
    left = {i: set(u) for i, u in nd.items() if lo < rank[i] <= hi}
    info = {u: unit_info(res, u) for us in left.values() for u in us}
    done, steps = set(), []
    while left:
        share = collections.Counter(u for us in left.values() for u in us - done)

        def cost(i):
            us = left[i] - done
            return len(us), -sum(share[u] - 1 for u in us), sum(info[u][0] or 1 for u in us), rank[i]
        i = min(left, key=cost)
        new = sorted(left[i] - done, key=lambda u: (u != nd[i][0], u))
        done |= set(new)
        built = sorted((j for j, us in left.items() if us <= done), key=lambda j: rank[j])
        for j in built:
            del left[j]
        steps.append(dict(crate=i, rank=rank[i], fix=[dict(package=u, errors=info[u][0], first=info[u][1]) for u in new],
                          builds=built))
    return steps


def to_raise(res, rt):
    """for each tier after the required one: the packages to fix (and crates to make build) to raise the tier to it"""
    nd = needs(res)
    rank = {c["id"]: c["rank"] for c in summarize(res)["C"]}
    out = []
    for hi in tiers_after(rt):
        cs = [i for i in nd if rank[i] <= hi]
        out.append(dict(top=hi, crates=len(cs), packages=len(set().union(*(set(nd[i]) for i in cs)))))
    return out


def cell(s, n=140):
    s = " ".join((s or "").split()).replace("|", "\\|")
    return (s[:n] + "…") if len(s) > n else s


def pct(a, b):
    return f"{100 * a / b:.1f}%" if b else "—"


def ratchet_of(res):
    """the required tier (passing.txt's `top N`) and what this survey raises it to (what tightening on main writes)"""
    top, protected = ratchet.load(PASSING) if PASSING.exists() else (0, set())
    n = res.get("top", n_top())
    return dict(top=top, next=ratchet.advance(top, res["crates"], n), step=ratchet.STEP, protected=len(protected),
                listed=n)


def rank_tiers(res, rt):
    """the measured crates by rank, STEP at a time (then extra.tsv's), with the ratchet's part in each"""
    C = summarize(res)["C"]
    n, top, nxt, step = rt["listed"], rt["top"], rt["next"], rt["step"]
    rows, cum_m, cum_b, shown_next = [], 0, 0, False
    for lo in range(0, n, step):
        hi = min(lo + step, n)
        cs = [c for c in C if lo < c["rank"] <= hi]
        b = sum(c["status"] == "builds" for c in cs)
        cum_m, cum_b = cum_m + len(cs), cum_b + b
        if hi <= top:
            part = "required"
        elif hi <= nxt:
            part = "required from this survey"
        elif not shown_next:
            part, shown_next = f"next: {len(cs) - b} of {len(cs)} to fix", True
        else:
            part = "measured only"
        rows.append(dict(label=f"{lo + 1}–{hi}", lo=lo + 1, hi=hi, measured=len(cs), builds=b, part=part, ratchet=part,
                         cum_label=f"top {hi}: {cum_b} / {cum_m} ({pct(cum_b, cum_m)})"))
    cs = [c for c in C if c["rank"] > n]
    if cs:
        b = sum(c["status"] == "builds" for c in cs)
        rows.append(dict(label="extra.tsv", lo=n + 1, hi=None, measured=len(cs), builds=b, ratchet="required once they build",
                         part="extra", cum_label=""))
    return rows


def tier_sentence(res, rt):
    C = summarize(res)["C"]
    top, nxt, n = rt["top"], rt["next"], rt["listed"]
    req = [c for c in C if c["rank"] <= max(top, nxt)]
    out = (f"every measured crate of the top {max(top, nxt)} builds ({sum(c['status'] == 'builds' for c in req)} of "
           f"{len(req)}), and must."
           if all(c["status"] == "builds" for c in req) else
           f"the top {top}: {sum(c['status'] != 'builds' for c in req)} of its {len(req)} measured crates do not build.")
    if nxt > top:
        out += f" This survey raises it from the top {top}."
    if max(top, nxt) < n:
        lo, hi = max(top, nxt), min((max(top, nxt) // rt["step"] + 1) * rt["step"], n)
        cs = [c for c in C if lo < c["rank"] <= hi]
        out += (f" Ranks {lo + 1} to {n} are measured only; the next tier, the top {hi}, needs "
                f"{sum(c['status'] != 'builds' for c in cs)} more of its {len(cs)} measured crates to build.")
    return out


def write_report(res, history):
    s = summarize(res)
    C, count, dl = s["C"], s["count"], s["dl"]
    allc = list(res["crates"].values())
    n_pm = sum(c["kind"] == "proc-macro" and c["status"] == "skipped" for c in allc)
    n_os = sum(c["kind"] == "other-platform" for c in allc)
    n_unb = sum(c["kind"] == UNBUILDABLE for c in allc)
    n_bin = sum(c["kind"] == "bin" for c in allc)
    o = ["# Crate support", "",
         "<!-- Generated by cratebench/survey/survey.py from cratebench/survey/results.json: do not edit by hand -->", "",
         f"Which of crates.io's most used crates zustc builds today: the top {res.get('top', len(allc))} crates by recent "
         f"downloads and {len(allc) - res.get('top', len(allc))} more ([crates.tsv](cratebench/survey/crates.tsv), "
         f"[extra.tsv](cratebench/survey/extra.tsv): tokio with all its features, embassy, embedded crates), each one "
         f"probed with its default features (or the ones named), built by zago for x86_64 Linux or the Wasm target "
         f"shown in the table. Proc-macro probes build and run a consumer with a native worker. Measured {res['date']} "
         f"on `{res['commit']}` "
         f"in {res['seconds'] // 60} min. The same data, with its history: the "
         f"[dashboard](https://mizchi.github.io/zust/crates/). How it is made: [cratebench/survey/](cratebench/survey/README.md).", "",
         "## Summary", "",
         "| status | crates | share of their downloads | meaning |", "|---|---:|---:|---|"]
    meaning = {"builds": "zago builds it and every dependency",
               "build-fail": "the check finds nothing, the build fails (code generation, linking)",
               "runtime-fail": "the consumer builds but fails its execution check",
               "blocked": "its own code checks (or is not read), a dependency's does not",
               "errors": "zustc reports errors in its own code",
               "panic": "zago or zustc panicked (exit 101) with no error reported: a compiler bug, its message is the error",
               "graph-fail": "zago cannot plan its graph (two versions of a crate, mizchi/zust#28, and others)",
               "timeout": f"a step over {TIMEOUT} s ({MEASURE_TIMEOUT} s for a crate measured only)",
               "fetch-fail": "cargo could not resolve or fetch it",
               "survey-error": "survey.py itself failed on it (a bug of the survey)"}
    for st in STATUSES:
        v = count[st]
        if v or st in ("builds", "errors", "blocked"):
            o.append(f"| {st} | {len(v)} / {len(C)} ({pct(len(v), len(C))}) | {pct(sum(c['downloads'] for c in v), dl)} | {meaning[st]} |")
    rt = ratchet_of(res)
    o += ["",
          f"- The required tier: {tier_sentence(res, rt)} See [By rank](#by-rank).",
          f"- Outside the measured profiles: {n_pm} proc-macro crates without a consumer probe, "
          f"{n_os} crates for other targets" + (f", {n_bin} programs (no library target)" if n_bin else "") +
          (f", {n_unb} that rustc does not build on x86_64 Linux either" if n_unb else "") + ".",
          f"- Errors zustc reports in the probes' graphs: **{s['n_err']}** in {len(s['with_err'])} of "
          f"{len(s['P'])} packages. A lower bound: zustc stops reading a crate at a syntax or macro error, and checks "
          "each function only up to its first error, so fixing one can show more."]
    if res.get("tests"):
        t = [c for c in C if c.get("tests")]
        m = [c for c in t if c["tests"] == "match"]
        o.append(f"- Own tests (`--tests`, the crates that build): {len(m)} of {len(t)} give the same result as "
                 "`cargo test`, test by test.")
    o += ["", "## By rank", "",
          f"Every measured crate of the required tier must build: the *Crate support ratchet* check of a pull request "
          f"and the survey on main fail otherwise ([passing.txt](cratebench/survey/passing.txt), `top N`). The ranks after "
          f"it are measured only. The survey on main raises the tier by {ratchet.STEP} ranks when every measured crate of "
          f"the next {ratchet.STEP} builds, so support grows a step at a time. *Measured*: the crates with a probe "
          "(not the proc macros without a consumer probe, the crates for other targets, nor the few that rustc does not "
          "build on x86_64 Linux either).", "",
          "*To raise the tier here*: the measured crates of the top N that do not build, and the packages with errors "
          "of their graphs (or the crates zago cannot plan or build): what it takes to make the top N required.", "",
          "| ranks | measured | build | share | the top N together | ratchet | to raise the tier here |",
          "|---|---:|---:|---:|---:|---|---|"]
    raise_ = {t["top"]: t for t in to_raise(res, rt)}
    for t in rank_tiers(res, rt):
        up = raise_.get(t["hi"])
        up = f"{up['crates']} crates, {up['packages']} packages" if up else ""
        o.append(f"| {t['label']} | {t['measured']} | {t['builds']} | {pct(t['builds'], t['measured'])} | "
                 f"{t['cum_label']} | {t['ratchet']} | {up} |")
    lo, hi = next_tier(rt)
    plan = tier_plan(res, lo, hi) if hi > lo else []
    if plan:
        o += ["", f"### The next tier, the top {hi}, in the order to fix it", "",
              f"Its {sum(len(st['builds']) for st in plan)} measured crates that do not build, a crate at a time: the one "
              f"with the fewest packages left to fix first (then the one whose packages the most of the others need). "
              f"*Fix*: the packages with errors its graph has that the steps before have not fixed, with their errors and "
              f"the first one; *builds then*: the crates of the tier that build after this step, as far as zustc shows "
              f"(it stops a crate at its first item error, so another can come next).", "",
              "| step | crate | rank | fix (errors) | first error | builds then |", "|---:|---|---:|---|---|---|"]
        n = 0
        for k, st in enumerate(plan, 1):
            n += len(st["builds"])
            fx_ = ", ".join(f["package"] + (f" ({f['errors']})" if f["errors"] else "") for f in st["fix"])
            more = [b for b in st["builds"] if b != st["crate"]]
            o.append(f"| {k} | {st['crate']} | {st['rank']} | {cell(fx_, 110)} | {cell(st['fix'][0]['first'], 100)} | "
                     f"{n} / {sum(len(x['builds']) for x in plan)}{' (and ' + ', '.join(more) + ')' if more else ''} |")
    o += ["", "## By category", "",
          "Crates of one kind tend to stop zustc in the same places. *Own errors*: the errors in the category's crates' "
          "own code; the kinds are the most common among them.", "",
          "| category | crates | builds | build-fail | blocked | errors | graph-fail | own errors | most common kinds |",
          "|---|---:|---:|---:|---:|---:|---:|---:|---|"]
    for cat, label in res.get("categories", CATEGORIES).items():
        cs = [c for c in C if c.get("category", "other") == cat]
        if not cs:
            continue
        n = lambda st: sum(c["status"] == st for c in cs) or ""
        ks = {}
        for c in cs:
            for e in (s["P"].get(f'{c["name"]} {c["version"]}', {}).get("errors") or []):
                ks[kind_of(e)] = ks.get(kind_of(e), 0) + 1
        top = "; ".join(f"{k} ({v})" for k, v in sorted(ks.items(), key=lambda kv: (-kv[1], kv[0]))[:2])
        o.append(f"| {label} | {len(cs)} | {n('builds')} | {n('build-fail')} | {n('blocked')} | {n('errors')} | "
                 f"{n('graph-fail')} | {sum(c['errors'] for c in cs) or ''} | {cell(top, 140)} |")
    fx = fixes(res)
    o += ["", "## What to fix, by importance", "",
          "Every error, grouped by the fix it needs ([issues.tsv](cratebench/survey/issues.tsv) names the fixes with a "
          "tracking issue; the rest are grouped by their text without names), and ordered by what the fix holds back. "
          "Each surveyed crate that does not build shares its downloads equally among the fixes its graph needs (every "
          "error in it, its own and its dependencies', or why zago cannot plan or build it); a fix's share is the sum. "
          "*Alone*: the crates that need only this fix, as far as zustc shows (it stops a crate at its first item "
          "error, so another can come next).", "",
          "| # | fix | issue | holds back | crates | alone | packages | errors | example |",
          "|---:|---|---|---:|---:|---|---:|---:|---|"]
    for n, g in enumerate(fx[:40], 1):
        al = ", ".join(g["alone"][:5]) + (" …" if len(g["alone"]) > 5 else "")
        iss = issue_cell(g)
        o.append(f"| {n} | {cell(g['fix'], 90)} | {iss} | {g['share']:.1f}% | {len(g['crates'])} | "
                 f"{len(g['alone'])}{': ' + al if al else ''} | {len(g['packages'])} | {g['errors']} | {cell(g['example'], 100)} |")
    no_issue = [g for g in fx if not g["issue"]]
    closed = sum(bool(g.get("closed")) for g in no_issue)
    o += ["", f"{len(fx)} fixes; {len(no_issue)} have no open tracking issue "
              f"(together {sum(g['share'] for g in no_issue):.1f}%)"
              + (f", {closed} of them fixed before under an issue that is closed now" if closed else "")
              + ". The top ones without an issue are the next to file (or, for a closed one, to reopen)."]
    o += ["", "## Packages with errors", "",
          "Packages with errors, ordered by the downloads of the surveyed crates that only they keep from checking "
          "(*alone*: no other package of the crate's graph has errors), then by how many surveyed crates need them. "
          "Errors are what zustc reports now; lines are the package's `.rs` lines.", "",
          "| package | errors | lines | alone | needed by | first error |", "|---|---:|---:|---|---:|---|"]
    for r in priorities(res)[:40]:
        al = ", ".join(c["name"] for c in sorted(r["alone"], key=lambda c: c["rank"])[:6]) + (" …" if len(r["alone"]) > 6 else "")
        o.append(f"| {r['package']} | {r['errors']} | {r['lines']} | {len(r['alone'])}{': ' + al if al else ''} | "
                 f"{len(r['need'])} | {cell(r['first'], 110)} |")
    nd = needs(res)
    pkg = {c["id"]: f'{c["name"]} {c["version"]}' for c in C}
    own = sum(u == [pkg[i]] for i, u in nd.items())
    dep = sum(pkg[i] not in u and u[0] in s["with_err"] for i, u in nd.items())
    other = sum(u[0] not in s["with_err"] for u in nd.values())
    deps_ = dependencies(res)
    o += ["", "## Dependencies", "",
          f"Of the {len(nd)} surveyed crates that do not build: {own} with errors in their own code only, {dep} in "
          f"their dependencies only, {len(nd) - own - dep - other} in both"
          + (f", and {other} that zago cannot plan, build or finish" if other else "")
          + ". The packages with errors that hold back other surveyed crates than their own, the most first: fixing "
          "one far down a graph helps every crate above it, but only the crates with nothing else to fix build. "
          "*Under it*: the packages with errors that its graph always has (from the locks' graph, every crate that "
          "needs it needs them too); fix them first. *Holds back*: the surveyed crates whose graph has it, other than "
          "itself. *Builds with what is under it*: the surveyed crates that build once it and the packages under it "
          "check, as far as zustc shows.", "",
          "| package | errors | holds back | builds with what is under it | under it | first error |",
          "|---|---:|---|---|---|---|"]
    for r in deps_[:40]:
        held = ", ".join(r["holds_back"][:5]) + (" …" if len(r["holds_back"]) > 5 else "")
        built = ", ".join(r["builds_with_under"][:5]) + (" …" if len(r["builds_with_under"]) > 5 else "")
        o.append(f"| {r['package']} | {r['errors']} | {len(r['holds_back'])}: {held} | "
                 f"{len(r['builds_with_under'])}{': ' + built if built else ''} | "
                 f"{cell(', '.join(q.split(' ')[0] for q in r['under']), 80) or '—'} | {cell(r['first'], 90)} |")
    gr = graph_reasons(res)
    if gr:
        o += ["", "## Graphs zago cannot plan", "",
              "zago's own gaps, before zustc reads anything: each one stops every crate whose graph has it.", "",
              "| reason | crates | crates (by rank) |", "|---|---:|---|"]
        for k, cs in gr:
            names = ", ".join(c["id"] for c in sorted(cs, key=lambda c: c["rank"]))
            o.append(f"| {cell(k, 150)} | {len(cs)} | {cell(names, 160)} |")
    mi = missing(res)
    if mi:
        o += ["", "## Names zustc cannot find", "",
              "*std*: a name the crate does not define, from the standard library (or `proc_macro`), that zustc's prelude "
              "does not have yet: each is a small addition. *crate*: one of the crate's own items, which zustc lost "
              "(name resolution, `cfg`, a macro's output).", "",
              "| name | of | kind | packages |", "|---|---|---|---|"]
        for r in mi[:50]:
            o.append(f"| `{r['name']}` | {'?' if r['own'] is None else 'crate' if r['own'] else 'std'} | {r['what']} | "
                     f"{cell(', '.join(r['packages']), 120)} |")
    o += ["", "## Errors by kind", "",
          "Each error's text without its place, names and numbers. A kind in many packages is one gap of zustc's.", "",
          "| kind | packages | errors | example |", "|---|---:|---:|---|"]
    for k, g in kinds(res)[:40]:
        o.append(f"| {cell(k, 90)} | {len(g['packages'])} | {g['errors']} | {cell(g['example'], 120)} |")
    o += ["", "## All crates", "", "By category, then by rank (the top N's; extra.tsv's come after). *Own errors*: in the "
          "crate's own code; *blocked by*: the packages of its graph with errors."]
    for cat, label in res.get("categories", CATEGORIES).items():
        cs = sorted((c for c in C if c.get("category", "other") == cat), key=lambda c: c["rank"])
        if not cs:
            continue
        o += ["", f"### {label}", "", "| # | crate | status | own errors | blocked by | first error |", "|---:|---|---|---:|---|---|"]
        for c in cs:
            st = c["status"]
            if c.get("target"):
                st += f" ({c['target']})"
            if c.get("tests"):
                st += f" (tests: {c['tests']})"
            bb = ", ".join(c.get("blocked_by", [])[:3]) + (" …" if len(c.get("blocked_by", [])) > 3 else "")
            feats = f" [{c['features']}]" if c.get("features") else ""
            o.append(f"| {c['rank']} | {c['name']} {c['version']}{feats} | {st} | {c['errors'] or ''} | {cell(bb, 60)} | "
                     f"{cell(c['first_error'], 100)} |")
    open(DOC, "w").write("\n".join(o) + "\n")
    write_todo(res, s, fx, rt, plan)
    print(f"{DOC}: {s['builds']} / {len(C)} build; {s['n_err']} errors in {len(s['with_err'])} packages")
    derived = dict(
        priorities=[dict(package=r["package"], errors=r["errors"], lines=r["lines"], first=r["first"],
                         alone=[c["id"] for c in sorted(r["alone"], key=lambda c: c["rank"])],
                         alone_downloads=sum(c["downloads"] for c in r["alone"]), needed_by=len(r["need"]))
                    for r in priorities(res)[:100]],
        kinds=[dict(kind=k, packages=sorted(g["packages"]), errors=g["errors"], example=g["example"]) for k, g in kinds(res)[:100]],
        fixes=fx[:150],
        # (all of them: `fixes` keeps the first 150)
        fix_count=len(fx), fixes_without_issue=sum(not g["issue"] for g in fx),
        missing=missing(res)[:100],
        graph_reasons=[dict(reason=k, crates=[c["id"] for c in sorted(cs, key=lambda c: c["rank"])]) for k, cs in graph_reasons(res)],
        ratchet=rt,
        # (the steps a list of their own: one line each in results.json)
        next_tier=dict(lo=lo, hi=hi),
        next_tier_steps=plan,
        to_raise=to_raise(res, rt),
        dependencies=deps_[:60])
    if history:
        head = ("# date\tcommit\tsurveyed\tbuilds\tbuild_fail\tblocked\terrors\tgraph_fail\tbuilds_downloads_pct\t"
                "error_count\tpackages_with_errors\trequired_top\n")
        lines = open(HISTORY).readlines() if os.path.exists(HISTORY) else []
        # (a column added since the file began: the header names it, the rows before it have no value there)
        if not lines or lines[0] != head:
            lines[:1 if lines and lines[0].startswith("#") else 0] = [head]
        lines.append("\t".join(map(str, [res["date"], res["commit"], len(C), s["builds"], len(count["build-fail"]),
                                          len(count["blocked"]), len(count["errors"]), len(count["graph-fail"]),
                                          f"{100 * s['builds_dl'] / dl:.2f}", s["n_err"], len(s["with_err"]),
                                          rt["next"]])) + "\n")
        open(HISTORY, "w").write("".join(lines))
    return derived


def save(res, derived):
    """results.json: the probes' results, and what the report derives from them (the dashboard reads both)"""
    res.update(derived)
    # (one line per crate, package, priority and kind: a survey's diff shows what changed, line by line)
    with open(RESULTS, "w") as h:
        h.write("{\n")
        keys = list(res)
        for n, k in enumerate(keys):
            v = res[k]
            end = ",\n" if n < len(keys) - 1 else "\n"
            if isinstance(v, dict) and k in ("crates", "packages"):
                h.write(f"{json.dumps(k)}: {{\n" + ",\n".join(f" {json.dumps(kk)}: {json.dumps(vv, ensure_ascii=False)}"
                                                         for kk, vv in v.items()) + "\n}" + end)
            elif isinstance(v, list):
                h.write(f"{json.dumps(k)}: [\n" + ",\n".join(f" {json.dumps(x, ensure_ascii=False)}" for x in v) + "\n]" + end)
            else:
                h.write(f"{json.dumps(k)}: {json.dumps(v, ensure_ascii=False)}" + end)
        h.write("}\n")


def tier_of(share):
    """an issue's tier from the share of the surveyed downloads its fixes hold back together"""
    return "T0" if share >= 2 else "T1" if share >= 1 else "T2"


def write_todo(res, s, fx, rt=None, plan=()):
    """TODO.md's "Crate coverage: what to fix next": the top fixes, between its markers (nothing when they are not there)"""
    if not os.path.exists(TODO):
        return
    text = open(TODO).read()
    start, end = "<!-- crate-priorities -->", "<!-- /crate-priorities -->"
    if start not in text or end not in text:
        return
    url = "https://github.com/mizchi/zust/issues/"
    o = [start, "",
         f"Survey of {res['date']} on `{res['commit']}`: {s['builds']} of {len(s['C'])} crates build "
         f"({pct(s['builds_dl'], s['dl'])} of their downloads); {s['n_err']} errors in {len(s['with_err'])} packages.", "",
         "| # | fix | issue | holds back | crates it alone unblocks |", "|---:|---|---|---:|---:|"]
    for n, g in enumerate(fx[:12], 1):
        iss = issue_cell(g, url, "none yet")
        o.append(f"| {n} | {cell(g['fix'], 80)} | {iss} | {g['share']:.1f}% | {len(g['alone'])} |")
    # (by issue: the issues' tiers, the labels T0 / T1 / T2 on GitHub)
    tot = {}
    for g in fx:
        if g["issue"]:
            t = tot.setdefault(g["issue"], dict(share=0.0, fixes=[]))
            t["share"] += g["share"]
            t["fixes"].append(g["fix"])
    if tot:
        o += ["", "By issue, with its tier (the issue's label: **T0** holds back 2% or more of the surveyed downloads "
                  "with all its fixes, **T1** 1% or more, **T2** less; relabel an issue when its tier here changes):", "",
              "| tier | issue | holds back | fixes | the largest |", "|---|---|---:|---:|---|"]
    else:
        o += ["", "By issue, with its tier: no fix the survey needs has an open issue."]
    for num, t in sorted(tot.items(), key=lambda kv: -kv[1]["share"]):
        o.append(f"| {tier_of(t['share'])} | [#{num}]({url}{num}) | {t['share']:.1f}% | {len(t['fixes'])} | "
                 f"{cell(t['fixes'][0], 70)} |")
    if plan:
        lo, hi = next_tier(rt)
        o += ["", f"The next tier of the ratchet, the top {hi}: {sum(len(st['builds']) for st in plan)} crates to make "
                  f"build, {sum(len(st['fix']) for st in plan)} packages to fix. In order (the crates with the fewest "
                  f"packages left first; [CRATES_SUPPORT.md](CRATES_SUPPORT.md#by-rank) has the steps): "
                  + ", ".join(st["crate"] + (f" (+{len(st['fix']) - 1})" if len(st["fix"]) > 1 else "") for st in plan)
                  + "."]
    nxt = [g for g in fx if not g["issue"]][:5]
    if nxt:
        o += ["", "No issue yet, the next to file: " + "; ".join(
            f"{cell(g['fix'], 60)} ({g['share']:.1f}%" + (f", closed #{g['closed']}" if g.get("closed") else "") + ")"
            for g in nxt) + "."]
    o += ["", end]
    a, b = text.index(start), text.index(end) + len(end)
    open(TODO, "w").write(text[:a] + "\n".join(o) + text[b:])


def cmd_report(a):
    res = json.load(open(RESULTS))
    res.setdefault("top", n_top())
    res.setdefault("categories", CATEGORIES)
    if a.commit:
        res["commit"] = a.commit
    save(res, write_report(res, a.history))


def main():
    ap = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    sub = ap.add_subparsers(dest="cmd", required=True)
    p = sub.add_parser("list")
    p.add_argument("--top", type=int, default=1000)
    p.add_argument("--extend", action="store_true",
                   help="keep the top crates listed (rank, version, downloads) and add the next most downloaded ones")
    p = sub.add_parser("lock")
    p.add_argument("--work")
    p.add_argument("--fresh", action="store_true", help="resolve every version again (the latest that fit)")
    p.add_argument("--no-fetch", action="store_true", help="resolve only: do not download the sources")
    p = sub.add_parser("run")
    p.add_argument("names", nargs="*")
    p.add_argument("-j", "--parallel", type=int, default=max(1, (os.cpu_count() or 2) // 2))
    p.add_argument("--tests", action="store_true")
    p.add_argument("--work")
    p.add_argument("--commit")
    p.add_argument("--history", action="store_true")
    p = sub.add_parser("native", help="build every rank with zustc proc macros and no skipped probes")
    p.add_argument("--zustc-scripts", action="store_true", help="also require --build-script-compiler zustc")
    p.add_argument("--top", type=int, default=300)
    p.add_argument("-j", "--parallel", type=int, default=max(1, (os.cpu_count() or 2) // 2))
    p.add_argument("--work")
    p = sub.add_parser("verify", help="build the protected crate profiles")
    p.add_argument("-j", "--parallel", type=int, default=max(1, (os.cpu_count() or 2) // 2))
    p.add_argument("--work")
    p.add_argument("--base", type=Path, help="base branch baseline, to catch removed entries")
    p = sub.add_parser("report")
    p.add_argument("--commit")
    p.add_argument("--history", action="store_true")
    a = ap.parse_args()
    {"list": cmd_list, "lock": cmd_lock, "run": cmd_run, "native": cmd_native, "verify": cmd_verify, "report": cmd_report}[a.cmd](a)


if __name__ == "__main__":
    main()
