# Stage 5: one row per API item, written as site/dashboard/stdapi.json for the dashboard's std API section.
import json, os, re, subprocess, sys
from collections import Counter
from datetime import datetime, timezone
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from common import DOCS_TOOLCHAIN, ROOT, RUSTC_TOOLCHAIN, SITE_DATA, load

INTS = ['u8', 'u16', 'u32', 'u64', 'u128', 'usize', 'i8', 'i16', 'i32', 'i64', 'i128', 'isize']
KIND = {'struct': 'type', 'enum': 'type', 'union': 'type', 'type_alias': 'type', 'trait': 'trait',
        'function': 'function', 'constant': 'constant', 'method': 'method', 'assoc_const': 'associated const',
        'trait_method': 'trait method', 'variant': 'variant', 'trait_impl': 'trait impl'}


def reason(msg):
    """What zustc's first error says is missing."""
    if re.search(r'takes \d+ type arguments|missing generics', msg):
        return 'generic arguments differ'
    if re.search(r'cannot find type|cannot find trait', msg):
        return 'no such type or trait'
    if re.search(r'cannot find value|unsupported path|cannot find function', msg):
        return 'no such function or value'
    if re.search(r'no method|no associated|unsupported raw pointer method', msg):
        return 'no such method or associated item'
    if 'trait bound' in msg:
        return 'no such trait impl'
    if 'mismatched' in msg:
        return 'types differ'
    return 'other'


def owner(p):
    """The type or trait an item belongs to; the integer types are one group."""
    a = p['api']
    if p['cat'] in ('method', 'assoc_const', 'variant', 'trait_method'):
        ty = re.match(r'^(.*)::[^:]+$', a).group(1)
        if ty in INTS:
            return 'the 12 integer types'
        if ty in ('f32', 'f64'):
            return 'f32, f64'
        return ty
    if p['cat'] == 'trait_impl':
        m = re.match(r'impl (\S+?)(<.*>)? for ', a)
        return m.group(1) if m else ''
    return ''


def module_of(p):
    """std::<first module> of the item (of the implementing type for a trait impl); primitive for the built-in types."""
    a = p['api']
    if p['cat'] == 'trait_impl':
        # Trait arguments can contain spaces, as in PartialEq<&'static [U]>.
        a = a.partition(' for ')[2]
        a = re.sub(r"^(?:&(?:'static )?(?:mut )?)+", '', a)
    return '::'.join(a.split('::')[:2]) if a.startswith('std::') else 'primitive'


def out_of(*cmd):
    return subprocess.run(cmd, capture_output=True, text=True, cwd=ROOT).stdout.strip()


if __name__ == '__main__':
    probes, valid, res = load('probes.pkl'), load('oracle.pkl'), load('zust.pkl')
    cols = ['api', 'kind', 'module', 'owner', 'since', 'deprecated', 'ok', 'reason', 'error', 'probe']
    rows = []
    for pid, (rc, errs) in res.items():
        p = probes[pid]
        ok = rc == 0 and not errs
        msg = '' if ok else (errs[0][2] if errs else 'zustc exited with %s' % rc)
        rows.append([p['api'], KIND[p['cat']], module_of(p), owner(p), p['since'], p['deprecated'], ok,
                     None if ok else reason(msg), None if ok else msg, p['variants'][valid[pid]]])
    rows.sort(key=lambda r: (r[6], r[2], r[3], r[0]))
    head = out_of('git', 'rev-parse', 'HEAD')
    data = {
        'generated_at': datetime.now(timezone.utc).strftime('%Y-%m-%dT%H:%M:%SZ'),
        'zust_commit': head[:7],
        # (local changes to what zustc is built from; zustc itself is taken to be built from the tree as it is)
        'zust_dirty': bool(out_of('git', 'status', '--porcelain', '--untracked-files=no', '--', 'src', 'crates', 'build.rs',
                                  'Cargo.toml', 'Cargo.lock')),
        'rustc': out_of('rustc', '+' + RUSTC_TOOLCHAIN, '--version'),
        'docs': out_of('rustc', '+' + DOCS_TOOLCHAIN, '--version'),
        'probes': len(probes),
        'unverified': len(probes) - len(valid),
        'cols': cols,
        'rows': rows,
    }
    # (one row to a line, so that a new measurement's diff shows the items that changed)
    rows_json = ',\n'.join(json.dumps(r, ensure_ascii=False, separators=(',', ':')) for r in data.pop('rows'))
    with open(SITE_DATA, 'w') as f:
        f.write(json.dumps(data, ensure_ascii=False, separators=(',', ':'))[:-1] + ',"rows":[\n' + rows_json + '\n]}\n')
    live = [r for r in rows if not r[5]]
    t, m = Counter(r[1] for r in live), Counter(r[1] for r in live if not r[6])
    for k in KIND.values():
        if t[k]:
            print('%-18s %6d %6d missing %5.1f%% pass' % (k, t[k], m[k], 100 * (t[k] - m[k]) / t[k]))
            t[k] = 0
    print(os.path.relpath(SITE_DATA, ROOT), len(rows), 'rows', os.path.getsize(SITE_DATA), 'bytes')
