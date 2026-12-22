# Stages 4 and 5 again, from the probes site/dashboard/stdapi.json already holds: `zustc check` on the probe of each of
# its rows, and the JSON written again with what zustc says now. It needs neither rustc 1.100.1 nor the docs toolchain
# (each row's probe is the variant rustc accepted when the JSON was made), so it is the one to run after a change to
# zustc on a machine without them. A new rustc or new probes still take the five stages.
#   python3 scripts/stdapi/recheck.py           check every row and rewrite the JSON
#   python3 scripts/stdapi/recheck.py --dry     check and print the counts, and the rows that changed, only
import json, os, sys
from collections import Counter
from concurrent.futures import ProcessPoolExecutor
from datetime import datetime, timezone
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from common import SITE_DATA, ZUSTC, body_of, run_zustc, work, write_file
from site_data import KIND, out_of, reason

JOBS = int(os.environ.get('JOBS', '4'))


def one(args):
    i, text = args
    path = work('recheck', 'p%d.rs' % i)
    write_file(path, [(i, body_of(text, str(i)))], '#![allow(unused)]', 'fn main() {}')
    return (i,) + run_zustc(path)


if __name__ == '__main__':
    if not os.path.exists(ZUSTC):
        sys.exit('no zustc at %s (cargo build --release, or set ZUSTC)' % ZUSTC)
    dry = '--dry' in sys.argv[1:]
    with open(SITE_DATA) as f:
        data = json.load(f)
    cols = data['cols']
    at = {c: k for k, c in enumerate(cols)}
    rows = data['rows']
    os.makedirs(work('recheck'), exist_ok=True)
    changed = []
    with ProcessPoolExecutor(JOBS) as ex:
        for i, rc, errs in ex.map(one, [(i, r[at['probe']]) for i, r in enumerate(rows)], chunksize=32):
            r = rows[i]
            ok = rc == 0 and not errs
            msg = '' if ok else (errs[0][2] if errs else 'zustc exited with %s' % rc)
            if ok != r[at['ok']]:
                changed.append((ok, r[at['api']]))
            r[at['ok']], r[at['reason']], r[at['error']] = ok, None if ok else reason(msg), None if ok else msg
    live = [r for r in rows if not r[at['deprecated']]]
    t, m = Counter(r[at['kind']] for r in live), Counter(r[at['kind']] for r in live if not r[at['ok']])
    for k in dict.fromkeys(KIND.values()):
        if t[k]:
            print('%-18s %6d %6d missing %5.1f%% pass' % (k, t[k], m[k], 100 * (t[k] - m[k]) / t[k]))
    items = [r for r in live if r[at['kind']] != 'trait impl']
    print('items, without trait impls: %.1f%% pass' % (100 * sum(1 for r in items if r[at['ok']]) / len(items)))
    print('now passing', sum(1 for ok, _ in changed if ok), 'now failing', sum(1 for ok, _ in changed if not ok))
    for ok, api in changed:
        print('  now passing:' if ok else '  now failing:', api)
    if dry:
        sys.exit(0)
    rows.sort(key=lambda r: (r[at['ok']], r[at['module']], r[at['owner']], r[at['api']]))
    data['generated_at'] = datetime.now(timezone.utc).strftime('%Y-%m-%dT%H:%M:%SZ')
    data['zust_commit'] = out_of('git', 'rev-parse', 'HEAD')[:7]
    data['zust_dirty'] = bool(out_of('git', 'status', '--porcelain', '--untracked-files=no', '--', 'src', 'crates', 'build.rs',
                                     'Cargo.toml', 'Cargo.lock'))
    # (as site_data.py writes it: one row to a line)
    rows_json = ',\n'.join(json.dumps(r, ensure_ascii=False, separators=(',', ':')) for r in data.pop('rows'))
    with open(SITE_DATA, 'w') as f:
        f.write(json.dumps(data, ensure_ascii=False, separators=(',', ':'))[:-1] + ',"rows":[\n' + rows_json + '\n]}\n')
    print(os.path.relpath(SITE_DATA, os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))),
          len(rows), 'rows', os.path.getsize(SITE_DATA), 'bytes')
