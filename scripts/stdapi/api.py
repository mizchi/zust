# Stage 1 (imported by probes.py): core, alloc and std from rust-docs-json, and the public path of each item under std.
# (rustup component add rust-docs-json --toolchain nightly-2026-11-24)
import json, os, subprocess, sys
from collections import Counter, defaultdict, deque
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from common import DOCS_TOOLCHAIN, LIMIT

D = subprocess.run(['rustc', '+' + DOCS_TOOLCHAIN, '--print', 'sysroot'], capture_output=True, text=True,
                   check=True).stdout.strip() + '/share/doc/rust/json'
NAMES = ('core', 'alloc', 'std')
C = {n: json.load(open(f'{D}/{n}.json')) for n in NAMES}
EXT = {n: {k: v['name'] for k, v in C[n]['external_crates'].items()} for n in NAMES}
BYPATH = {n: {} for n in NAMES}
for n in NAMES:
    for k, p in C[n]['paths'].items():
        if p['crate_id'] == 0:
            BYPATH[n].setdefault(tuple(p['path']), k)

def item(key):
    c, i = key
    return C[c]['index'].get(i)

def canon(c, iid):
    iid = str(iid)
    it = C[c]['index'].get(iid)
    if it is not None and it.get('crate_id') == 0:
        return (c, iid)
    p = C[c]['paths'].get(iid)
    if not p:
        return None
    cname = c if p['crate_id'] == 0 else EXT[c].get(str(p['crate_id']))
    if cname not in C:
        return None
    if p['crate_id'] == 0:
        return (c, iid) if iid in C[c]['index'] else None
    j = BYPATH[cname].get(tuple(p['path']))
    if j is None:
        return None
    return (cname, j)

def kind(it):
    return next(iter(it['inner']))

def ver(s):
    try:
        return tuple(int(x) for x in s.split('.'))
    except Exception:
        return None

def stab(it):
    st = it.get('stability')
    if not st:
        return None
    lv = st['level']
    if not isinstance(lv, dict) or 'stable' not in lv:
        return ('unstable', None)
    return ('stable', lv['stable']['since'])

def stable_ok(it):
    s = stab(it)
    if s is None:
        return None
    if s[0] != 'stable':
        return False
    v = ver(s[1])
    return v is not None and v <= LIMIT

# Traverse public module tree from std root.
PUB = defaultdict(list)          # key -> [path tuple]
root = ('std', str(C['std']['root']))
queue = deque([(root, ('std',))])
seen_mod = set()
while queue:
    mkey, mpath = queue.popleft()
    if (mkey, mpath) in seen_mod or len(mpath) > 8:
        continue
    seen_mod.add((mkey, mpath))
    m = item(mkey)
    if not m or kind(m) != 'module':
        continue
    for cid in m['inner']['module']['items']:
        ck = canon(mkey[0], cid)
        if not ck:
            continue
        ci = item(ck)
        if not ci:
            continue
        k = kind(ci)
        if k == 'use':
            if ci.get('visibility') != 'public':
                continue
            u = ci['inner']['use']
            if u['id'] is None:
                continue
            tk = canon(ck[0], u['id'])
            if not tk:
                continue
            ti = item(tk)
            if not ti:
                continue
            if u['is_glob']:
                if kind(ti) == 'module':
                    # glob: treat as a module whose children land at mpath
                    queue.append((tk, mpath))
                continue
            name = u['name']
            tkind = kind(ti)
            if tkind == 'module' and stable_ok(ti) is False:
                continue
            PUB[tk].append(mpath + (name,))
            if tkind == 'module':
                queue.append((tk, mpath + (name,)))
            continue
        if ci.get('visibility') != 'public' and k != 'macro':
            continue
        name = ci.get('name')
        if not name:
            continue
        if k == 'module' and stable_ok(ci) is False:
            continue
        PUB[ck].append(mpath + (name,))
        if k == 'module':
            queue.append((ck, mpath + (name,)))

def best_path(key):
    ps = PUB.get(key)
    if not ps:
        return None
    ps = [p for p in ps if 'prelude' not in p and '__' not in ''.join(p)] or ps
    return min(ps, key=lambda p: (len(p), p))

if __name__ == '__main__':
    print('public items', len(PUB))
    print(Counter(kind(item(k)) for k in PUB))
