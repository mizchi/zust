# Paths, toolchains and the compiler runners shared by the std API coverage scripts.
import json, os, pickle, re, subprocess

ROOT = os.path.abspath(os.path.join(os.path.dirname(os.path.abspath(__file__)), '..', '..'))
# (probes, rustc's verdicts and zustc's results; tens of thousands of small files under it)
WORK = os.environ.get('STDAPI_WORK', os.path.join(ROOT, 'out', 'stdapi'))
ZUSTC = os.environ.get('ZUSTC', os.path.join(ROOT, 'target', 'release', 'zustc'))
# The rustc the probes must compile with, and the toolchain whose rust-docs-json lists core, alloc and std.
# (the docs come from a later nightly: an item counts when it was stable in LIMIT)
RUSTC_TOOLCHAIN = '1.100.1'
DOCS_TOOLCHAIN = 'nightly-2026-11-24'
LIMIT = (1, 100, 1)
SITE_DATA = os.path.join(ROOT, 'site', 'dashboard', 'stdapi.json')


def work(*parts):
    os.makedirs(WORK, exist_ok=True)
    return os.path.join(WORK, *parts)


def load(name):
    with open(work(name), 'rb') as f:
        return pickle.load(f)


def save(name, obj):
    with open(work(name), 'wb') as f:
        pickle.dump(obj, f)


def body_of(text, tag):
    """A probe with its fn names made unique, so that several can share a file."""
    return text.replace('__P', '__P' + tag).replace('__N', '__N' + tag)


def write_file(path, units, header, footer):
    """units: list of (key, text). Writes them one after another; returns a map from line number to key."""
    lines = [header]
    owner = {}
    ln = header.count('\n') + 2
    for key, text in units:
        t = text.rstrip('\n')
        n = t.count('\n') + 1
        for i in range(n):
            owner[ln + i] = key
        lines.append(t)
        ln += n
    lines.append(footer)
    with open(path, 'w') as f:
        f.write('\n'.join(lines) + '\n')
    return owner


def run_rustc(path):
    """(returncode, [(line, code, message)]) of rustc's errors in path."""
    p = subprocess.run(['rustc', '+' + RUSTC_TOOLCHAIN, '--edition', '2024', '--crate-type', 'lib', '--emit=metadata',
                        '-o', path + '.rmeta', '-Awarnings', '--error-format=json', path],
                       capture_output=True, text=True, timeout=600)
    errs = []
    for line in p.stderr.splitlines():
        try:
            d = json.loads(line)
        except ValueError:
            continue
        if d.get('level') != 'error':
            continue
        lines = [s['line_start'] for s in d.get('spans', []) if s.get('is_primary') and s['file_name'] == path]
        if not lines:
            lines = [s['line_start'] for s in d.get('spans', []) if s['file_name'] == path]
        code = (d.get('code') or {}).get('code')
        errs.append((lines[0] if lines else None, code, d['message']))
    return p.returncode, errs


ZERR = re.compile(r'^error: (.+?):(\d+):(\d+): (.*)$')


def run_zustc(path):
    """(returncode, [(line, None, message)]) of zustc check's errors in path."""
    try:
        p = subprocess.run([ZUSTC, 'check', path, '--edition=2024'], capture_output=True, text=True, timeout=120)
    except subprocess.TimeoutExpired:
        return 'timeout', []
    errs = []
    base = os.path.basename(path)
    for line in (p.stdout + p.stderr).splitlines():
        m = ZERR.match(line)
        if m:
            ln = int(m.group(2)) if os.path.basename(m.group(1)) == base else None
            errs.append((ln, None, m.group(4)))
        elif line.startswith('error'):
            errs.append((None, None, line))
    return p.returncode, errs
