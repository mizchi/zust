# Stage 2: probes for each std API item stable in 1.100.1 (probes.pkl).
# A probe is a small non-generic fn that uses one item, with its type parameters replaced by concrete types (zustc does
# not check the body of a generic fn that is never called). Most items get several variants; rustc picks the valid one
# (oracle.py) and zustc is asked about that one (check.py).
import os, re, sys, json
from collections import Counter, defaultdict
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import api
from common import save
from api import C, item, canon, kind, stable_ok, stab, best_path, PUB

class Unrenderable(Exception):
    pass

def pub_of(c, iid):
    k = canon(c, iid)
    if not k:
        raise Unrenderable('no canon %s %s' % (c, iid))
    p = best_path(k)
    if not p:
        raise Unrenderable('no public path %s' % (k,))
    return k, p

EXCL_MODS = {'arch', 'intrinsics', 'simd', 'prelude', 'autodiff', 'assert_matches', 'f16', 'f128', 'random', 'async_iter',
             'unsafe_binder', 'field', 'contracts', 'bstr', 'pat', 'range', 'offload', 'gca', 'from', 'io_error', 'try_trait'}
OS_OK = {'unix', 'linux', 'fd', 'raw', 'net'}

def path_ok(p):
    if len(p) > 1 and p[1] in EXCL_MODS:
        return False
    if len(p) > 2 and p[1] == 'os' and p[2] not in OS_OK:
        return False
    return True

# ---------------------------------------------------------------- type rendering
class Env:
    def __init__(self, crate, types=None, lifetimes_static=False, self_ty=None):
        self.crate = crate
        self.types = dict(types or {})   # generic name -> rendered string, or None (omit)
        self.lifetimes_static = lifetimes_static
        self.self_ty = self_ty
        self.elide = False
        self.vi = 0

def lt(l, env):
    if getattr(env, 'elide', False) and l not in ("'static",):
        return None
    if l is None:
        return "'static" if env.lifetimes_static else None
    if env.lifetimes_static and l not in ("'static", "'_"):
        return "'static"
    return l

def render_args(args, env, turbofish=False):
    if args is None:
        return ''
    if 'angle_bracketed' in args:
        ab = args['angle_bracketed']
        out = []
        for a in ab['args']:
            if 'lifetime' in a:
                l = lt(a['lifetime'], env)
                if l and l != "'_":
                    out.append(l)
            elif 'type' in a:
                t = a['type']
                if 'generic' in t and t['generic'] in env.types and env.types[t['generic']] is None:
                    continue
                out.append(render(t, env))
            elif 'const' in a:
                cst = a['const']
                ex = cst.get('expr') or ''
                if ex in env.types and env.types[ex] is not None:
                    out.append(env.types[ex])
                elif ex.startswith('{') or not re.fullmatch(r'[0-9_a-z]+|true|false', ex.strip()):
                    raise Unrenderable('const arg %s' % ex)
                else:
                    out.append(cst.get('value') or ex)
            elif a == 'infer' or 'infer' in a:
                out.append('_')
        for cn in ab.get('constraints', []):
            b = cn['binding']
            if 'equality' in b:
                eq = b['equality']
                if 'type' in eq:
                    out.append('%s = %s' % (cn['name'], render(eq['type'], env)))
                else:
                    raise Unrenderable('const equality')
            else:
                out.append('%s: %s' % (cn['name'], render_bounds(b['constraint'], env)))
        if not out:
            return ''
        return ('::' if turbofish else '') + '<' + ', '.join(out) + '>'
    if 'parenthesized' in args:
        pz = args['parenthesized']
        s = '(' + ', '.join(render(t, env) for t in pz['inputs']) + ')'
        if pz['output'] is not None:
            s += ' -> ' + render(pz['output'], env)
        return s
    raise Unrenderable('args %s' % list(args))

ATOMIC = ('std', 'sync', 'atomic', 'Atomic')

def atomic_name(p, env=None):
    """The public alias of Atomic<T>. Only the probe needs AtomicPtr's type argument."""
    args = (p.get('args') or {}).get('angle_bracketed', {}).get('args', [])
    inner = args[0]['type'] if args else {}
    if 'primitive' in inner:
        return 'std::sync::atomic::Atomic' + inner['primitive'].capitalize()
    if 'raw_pointer' in inner:
        arg = '<%s>' % render(inner['raw_pointer']['type'], env) if env is not None else ''
        return 'std::sync::atomic::AtomicPtr' + arg
    raise Unrenderable('Atomic arg')

def render_path(p, env, turbofish=False):
    k, pp = pub_of(env.crate, p['id'])
    it = item(k)
    if it is not None and kind(it) == 'type_alias' and False:
        pass
    if not path_ok(pp):
        raise Unrenderable('excluded path %s' % '::'.join(pp))
    if tuple(pp) == ATOMIC:
        return atomic_name(p, env)
    return '::'.join(pp) + render_args(p.get('args'), env, turbofish)

def render_bounds(bounds, env):
    out = []
    for b in bounds:
        if 'trait_bound' in b:
            tb = b['trait_bound']
            s = render_path(tb['trait'], env)
            gp = tb.get('generic_params') or []
            if gp:
                ls = [g['name'] for g in gp if 'lifetime' in g['kind']]
                if ls and not env.lifetimes_static:
                    s = 'for<%s> %s' % (', '.join(ls), s)
                elif ls:
                    # lifetimes of a HRTB stay bound
                    s = 'for<%s> %s' % (', '.join(ls), s)
            mod = tb.get('modifier')
            if mod == 'maybe':
                s = '?' + s
            elif mod not in (None, 'none'):
                raise Unrenderable('modifier %s' % mod)
            out.append(s)
        elif 'outlives' in b:
            l = lt(b['outlives'], env)
            if l:
                out.append(l)
        elif 'use' in b:
            continue
    return ' + '.join(out) if out else "'static"

def render(t, env):
    if 'generic' in t:
        g = t['generic']
        if g == 'Self':
            if env.self_ty is None:
                raise Unrenderable('Self')
            return env.self_ty
        if g in env.types:
            v = env.types[g]
            if v is None:
                raise Unrenderable('omitted generic %s used' % g)
            if v.startswith('CLOSURE|'):
                raise Unrenderable('closure type named')
            return v
        raise Unrenderable('free generic %s' % g)
    if 'primitive' in t:
        p = t['primitive']
        if p in ('f16', 'f128'):
            raise Unrenderable('f16/f128')
        if p == 'never':
            return '!'
        return p
    if 'resolved_path' in t:
        return render_path(t['resolved_path'], env)
    if 'borrowed_ref' in t:
        br = t['borrowed_ref']
        l = lt(br['lifetime'], env)
        s = '&' + (l + ' ' if l else '') + ('mut ' if br['is_mutable'] else '')
        inner = render(br['type'], env)
        if inner.startswith('dyn ') and '+' in inner:
            inner = '(' + inner + ')'
        return s + inner
    if 'raw_pointer' in t:
        rp = t['raw_pointer']
        inner = render(rp['type'], env)
        if inner.startswith('dyn ') and '+' in inner:
            inner = '(' + inner + ')'
        return ('*mut ' if rp['is_mutable'] else '*const ') + inner
    if 'slice' in t:
        return '[' + render(t['slice'], env) + ']'
    if 'array' in t:
        a = t['array']
        ln = a['len']
        if not re.fullmatch(r'[0-9_]+(usize)?', ln.strip()):
            if ln.strip() in env.types and env.types[ln.strip()]:
                ln = env.types[ln.strip()]
            else:
                raise Unrenderable('array len %s' % ln)
        return '[%s; %s]' % (render(a['type'], env), ln)
    if 'tuple' in t:
        ts = [render(x, env) for x in t['tuple']]
        if len(ts) == 1:
            return '(' + ts[0] + ',)'
        return '(' + ', '.join(ts) + ')'
    if 'dyn_trait' in t:
        dt = t['dyn_trait']
        parts = []
        for pt in dt['traits']:
            s = render_path(pt['trait'], env)
            gp = pt.get('generic_params') or []
            ls = [g['name'] for g in gp if 'lifetime' in g['kind']]
            if ls:
                s = 'for<%s> %s' % (', '.join(ls), s)
            parts.append(s)
        if dt.get('lifetime'):
            l = lt(dt['lifetime'], env)
            if l and l != "'_":
                parts.append(l)
        return 'dyn ' + ' + '.join(parts)
    if 'impl_trait' in t:
        return 'impl ' + render_bounds(t['impl_trait'], env)
    if 'function_pointer' in t:
        fp = t['function_pointer']
        sig = fp['sig']
        hdr = fp['header']
        pre = ''
        ls = [g['name'] for g in fp.get('generic_params') or [] if 'lifetime' in g['kind']]
        if ls:
            pre = 'for<%s> ' % ', '.join(ls)
        if hdr.get('is_unsafe'):
            pre += 'unsafe '
        abi = hdr.get('abi')
        if abi and abi != 'Rust':
            if isinstance(abi, dict):
                a = next(iter(abi))
                pre += 'extern "%s" ' % a
            else:
                pre += 'extern "%s" ' % abi
        s = pre + 'fn(' + ', '.join(render(x[1], env) for x in sig['inputs']) + ')'
        if sig['output'] is not None:
            s += ' -> ' + render(sig['output'], env)
        return s
    if 'qualified_path' in t:
        q = t['qualified_path']
        st = render(q['self_type'], env)
        if q['trait'] is None:
            raise Unrenderable('inherent assoc type')
        tr = render_path(q['trait'], env)
        return '<%s as %s>::%s%s' % (st, tr, q['name'], render_args(q.get('args'), env))
    if 'infer' in t:
        return '_'
    raise Unrenderable('type %s' % list(t))

def mentions_generic(t, name):
    return ('"generic": "%s"' % name) in json.dumps(t)

# ---------------------------------------------------------------- choosing concrete types
def trait_key(b, crate):
    tb = b.get('trait_bound')
    if not tb:
        return None
    try:
        k, p = pub_of(crate, tb['trait']['id'])
    except Unrenderable:
        return (tb['trait']['path'].split('::')[-1], None, tb)
    return (p[-1], p, tb)

def first_type_arg(tb):
    a = tb['trait'].get('args')
    if a and 'angle_bracketed' in a:
        for x in a['angle_bracketed']['args']:
            if 'type' in x:
                return x['type']
    return None

def constraint(tb, name):
    a = tb['trait'].get('args')
    if a and 'angle_bracketed' in a:
        for cn in a['angle_bracketed'].get('constraints', []):
            if cn['name'] == name and 'equality' in cn['binding'] and 'type' in cn['binding']['equality']:
                return cn['binding']['equality']['type']
    return None

IMPLEMENTORS = {}
def implementors(trait_key_):
    # concrete types that implement the trait (no generics), from the trait's own implementations list
    if trait_key_ in IMPLEMENTORS:
        return IMPLEMENTORS[trait_key_]
    out = []
    it = item(trait_key_)
    if it and kind(it) == 'trait':
        for iid in it['inner']['trait']['implementations']:
            k = canon(trait_key_[0], iid)
            if not k:
                continue
            im = item(k)
            if not im or kind(im) != 'impl':
                continue
            imi = im['inner']['impl']
            if imi['is_negative'] or imi['is_synthetic']:
                continue
            if any('type' in g['kind'] or 'const' in g['kind'] for g in imi['generics']['params']):
                continue
            try:
                s = render(imi['for'], Env(k[0], lifetimes_static=True))
            except Unrenderable:
                continue
            if s not in out:
                out.append(s)
            if len(out) >= 4:
                break
    IMPLEMENTORS[trait_key_] = out
    return out

def candidates(bounds, env, crate, unsized_ok):
    """Ordered concrete types for a type parameter with these bounds."""
    keys = [trait_key(b, crate) for b in bounds]
    keys = [k for k in keys if k]
    names = [k[0] for k in keys]
    mods = {k[0]: (k[1] or ()) for k in keys}
    tbs = {k[0]: k[2] for k in keys}
    def r(t):
        try:
            return render(t, env)
        except Unrenderable:
            return None
    c = []
    def add(*xs):
        for x in xs:
            if x and x not in c:
                c.append(x)
    for n in names:
        tb = tbs[n]
        m = mods[n]
        if n in ('Fn', 'FnMut', 'FnOnce'):
            a = tb['trait'].get('args')
            if a and 'parenthesized' in a:
                pz = a['parenthesized']
                import copy
                e2 = copy.copy(env)
                e2.elide = True
                for ee in (e2, env):
                    try:
                        insl = [render(x, ee) for x in pz['inputs']]
                        out = render(pz['output'], env) if pz['output'] is not None else None
                        if ee is e2:
                            add('CLOSURE|' + json.dumps([insl, out, False]))
                            add('CLOSURE|' + json.dumps([insl, out, True]))
                        add('fn(%s)%s' % (', '.join(insl), (' -> ' + out) if out else ''))
                    except Unrenderable:
                        pass
        elif n == 'Iterator' or n in ('DoubleEndedIterator', 'ExactSizeIterator', 'FusedIterator', 'TrustedLen'):
            it_ = constraint(tb, 'Item')
            x = r(it_) if it_ else None
            if x:
                add('std::vec::IntoIter<%s>' % x)
            else:
                add('std::vec::IntoIter<i32>', 'std::ops::Range<i32>')
        elif n == 'IntoIterator':
            it_ = constraint(tb, 'Item')
            x = r(it_) if it_ else None
            if x:
                add('Vec<%s>' % x, 'std::option::Option<%s>' % x)
            else:
                add('Vec<i32>', 'std::ops::Range<i32>')
        elif n == 'FromIterator':
            x = r(first_type_arg(tb)) if first_type_arg(tb) else 'i32'
            add('Vec<%s>' % x, 'String')
        elif n == 'Extend':
            x = r(first_type_arg(tb)) if first_type_arg(tb) else 'i32'
            add('Vec<%s>' % x, 'String')
        elif n == 'Pattern':
            add('char', "&'static str")
        elif n in ('AsRef', 'Borrow'):
            x = r(first_type_arg(tb)) if first_type_arg(tb) else None
            if x == 'str':
                add("&'static str", 'String')
            elif x == 'std::path::Path':
                add("&'static str", 'std::path::PathBuf')
            elif x == 'std::ffi::OsStr':
                add("&'static str", 'std::ffi::OsString')
            elif x == '[u8]':
                add("&'static [u8]", 'Vec<u8>')
            elif x and x.startswith('['):
                add('Vec<%s>' % x[1:-1])
            elif x:
                add(x, '&%s' % x)
        elif n == 'AsMut':
            x = r(first_type_arg(tb)) if first_type_arg(tb) else None
            if x and x.startswith('['):
                add('Vec<%s>' % x[1:-1])
        elif n in ('Into', 'TryInto'):
            x = r(first_type_arg(tb)) if first_type_arg(tb) else None
            if x == 'String':
                add("&'static str")
            if x == 'std::boxed::Box<dyn std::error::Error + std::marker::Send + std::marker::Sync>':
                add("&'static str")
            if x:
                add(x)
        elif n in ('From', 'TryFrom'):
            x = r(first_type_arg(tb)) if first_type_arg(tb) else None
            if x:
                add(x)
        elif n == 'Read' and 'io' in m:
            add("&'static [u8]", 'std::io::Empty')
        elif n == 'BufRead':
            add("&'static [u8]", 'std::io::Empty')
        elif n == 'Write' and 'io' in m:
            add('Vec<u8>', 'std::io::Sink')
        elif n == 'Write' and 'fmt' in m:
            add('String')
        elif n == 'Seek':
            add('std::io::Cursor<Vec<u8>>')
        elif n == 'Hasher':
            add('std::collections::hash_map::DefaultHasher')
        elif n == 'BuildHasher':
            add('std::collections::hash_map::RandomState')
        elif n == 'Error':
            add('std::io::Error', 'std::fmt::Error')
        elif n == 'RangeBounds':
            x = r(first_type_arg(tb)) if first_type_arg(tb) else 'usize'
            add('std::ops::Range<%s>' % x)
        elif n == 'SliceIndex':
            x = r(first_type_arg(tb)) if first_type_arg(tb) else None
            if x == 'str':
                add('std::ops::Range<usize>')
            else:
                add('usize', 'std::ops::Range<usize>')
        elif n == 'ToSocketAddrs':
            add("&'static str", 'std::net::SocketAddr')
        elif n in ('Future', 'IntoFuture'):
            o = constraint(tb, 'Output')
            x = r(o) if o else 'i32'
            add('std::future::Ready<%s>' % x)
        elif n == 'Termination':
            add('()')
        elif n in ('Deref', 'DerefMut'):
            tt = constraint(tb, 'Target')
            x = r(tt) if tt else None
            if x:
                add('std::boxed::Box<%s>' % x)
            add('std::boxed::Box<i32>', 'String')
        elif n == 'ToOwned':
            add('str', 'i32', '[i32]')
        elif n in ('Sum', 'Product', 'Step'):
            add('i32')
        elif n == 'Any':
            add('i32')
        elif n == 'Allocator':
            add('std::alloc::System')
        elif n == 'GlobalAlloc':
            add('std::alloc::System')
        elif n == 'Wake':
            pass
        elif n == 'AsFd':
            add('std::fs::File', 'std::io::Stdin')
        elif n == 'AsRawFd':
            add('std::fs::File')
        elif n == 'FromRawFd' or n == 'IntoRawFd' or n == 'From' :
            add('std::fs::File')
        elif n == 'Display' or n == 'Debug' or n == 'ToString':
            add('i32', "&'static str")
        elif n in ('Pointee', 'Thin'):
            add('i32')
        elif n == 'Unsize':
            pass
        elif n in ('Copy', 'Clone', 'Default', 'PartialEq', 'Eq', 'PartialOrd', 'Ord', 'Hash', 'Send', 'Sync', 'Unpin',
                   'Sized', 'FromStr', 'Add', 'Sub', 'Mul', 'Div', 'Rem', 'Neg', 'Not', 'BitAnd', 'BitOr', 'BitXor',
                   'Shl', 'Shr', 'AddAssign', 'SubAssign', 'MulAssign', 'DivAssign', 'RemAssign', 'UnwindSafe',
                   'RefUnwindSafe', 'Freeze'):
            add('i32')
    nspec = len(c)
    add('i32')
    if unsized_ok:
        add('str', '[i32]')
    add('String', 'u8')
    # implementors of the first non-marker trait
    for n in names:
        k = keys[names.index(n)]
        if k[1] is None:
            continue
        try:
            tk, _ = pub_of(crate, k[2]['trait']['id'])
        except Unrenderable:
            continue
        for s in implementors(tk):
            add(s)
    return c, nspec

def collect_bounds(generics_list):
    """Map generic type name -> list of bounds (from params and where predicates)."""
    bounds = defaultdict(list)
    maybe = set()
    for g in generics_list:
        for p in g['params']:
            if 'type' in p['kind']:
                bounds[p['name']].extend(p['kind']['type']['bounds'] or [])
        for wp in g['where_predicates']:
            if 'bound_predicate' in wp:
                bp = wp['bound_predicate']
                if 'generic' in bp['type']:
                    bounds[bp['type']['generic']].extend(bp['bounds'])
    for n, bs in bounds.items():
        for b in bs:
            tb = b.get('trait_bound')
            if tb and tb.get('modifier') == 'maybe':
                maybe.add(n)
    return bounds, maybe

def type_params(generics_list):
    out = []
    for g in generics_list:
        for p in g['params']:
            if 'type' in p['kind']:
                out.append((p['name'], p['kind']['type']))
            elif 'const' in p['kind']:
                out.append((p['name'], {'const': p['kind']['const']}))
    return out

def depends(bounds_of, name, all_names):
    s = json.dumps(bounds_of)
    return [n for n in all_names if n != name and ('"generic": "%s"' % n) in s]

ALLOC_TRAITS = {'Allocator'}

def is_alloc_param(name, kd):
    for b in kd.get('bounds') or []:
        tb = b.get('trait_bound')
        if tb and tb['trait']['path'].split('::')[-1] in ALLOC_TRAITS:
            return True
    return False

def struct_defaults(self_t, crate):
    """Impl generic names that fill a defaulted param of the self type -> rendered default (None = omit)."""
    out = {}
    if not self_t or 'resolved_path' not in self_t:
        return out
    rp = self_t['resolved_path']
    k = canon(crate, rp['id'])
    it = item(k) if k else None
    if not it or kind(it) not in ('struct', 'enum', 'union'):
        return out
    params = it['inner'][kind(it)]['generics']['params']
    a = rp.get('args')
    if not a or 'angle_bracketed' not in a:
        return out
    for prm, arg in zip(params, a['angle_bracketed']['args']):
        if 'type' in prm['kind'] and prm['kind']['type'].get('default') is not None and 'type' in arg and 'generic' in arg['type']:
            try:
                d = render(prm['kind']['type']['default'], Env(k[0], lifetimes_static=True))
            except Unrenderable:
                d = None
            out[arg['type']['generic']] = d
    return out

def envs_for(generics_list, crate, self_render=None, nvariants=3, lifetimes_static=False, extra_omit=(), defaults=None):
    """Yield up to nvariants Envs with concrete types for the type params."""
    tps = type_params(generics_list)
    bounds, maybe = collect_bounds(generics_list)
    names = [n for n, _ in tps]
    # order: params whose bounds do not mention other params first
    order = []
    pending = list(names)
    for _ in range(len(names) + 1):
        for n in list(pending):
            deps = [d for d in depends(bounds.get(n, []), n, names) if d in pending]
            if not deps:
                order.append(n)
                pending.remove(n)
    order += pending
    kinds = dict(tps)
    envs = []
    for v in range(nvariants):
        env = Env(crate, lifetimes_static=lifetimes_static)
        env.vi = v
        ok = True
        for n in order:
            kd = kinds[n]
            if 'const' in kd:
                ty = kd['const']['type']
                prim = ty.get('primitive')
                env.types[n] = {'usize': '2', 'bool': 'true', 'char': "'a'", 'u8': '2', 'i32': '2'}.get(prim, '2')
                continue
            if is_alloc_param(n, {'bounds': bounds.get(n, [])}) or n in extra_omit:
                env.types[n] = None
                continue
            if defaults and n in defaults and defaults[n] is not None and v == 0:
                env.types[n] = defaults[n]
                continue
            # Self in bounds of a param is resolved through env.self_ty
            if self_render is not None:
                try:
                    env.self_ty = self_render(env)
                except Unrenderable:
                    env.self_ty = None
            cs, nspec = candidates(bounds.get(n, []), env, crate, n in maybe)
            lim = nspec if nspec else len(cs)
            env.types[n] = cs[min(v, lim - 1)]
        if self_render is not None:
            try:
                env.self_ty = self_render(env)
            except Unrenderable:
                ok = False
        if ok and not any(e.types == env.types for e in envs):
            envs.append(env)
        if not tps:
            break
    return envs

# ---------------------------------------------------------------- probes
def closure_expr(marker):
    insl, out, annotated = json.loads(marker[len('CLOSURE|'):])
    ps = ', '.join(('_: %s' % t) if annotated else '_' for t in insl)
    if out is None:
        return '|%s| {}' % ps
    return '|%s| -> %s { loop {} }' % (ps, out)

def fn_parts(fn, env, crate=None):
    """Render the inputs of fn (sig) with env. Returns (params, args, recv, lets)"""
    sig = fn['sig']
    params, args, lets = [], [], []
    recv = None
    for i, (nm, ty) in enumerate(sig['inputs']):
        if 'generic' in ty and (env.types.get(ty['generic']) or '').startswith('CLOSURE|'):
            args.append(closure_expr(env.types[ty['generic']]))
            continue
        if 'impl_trait' in ty:
            cs, nspec = candidates(ty['impl_trait'], env, crate or env.crate, False)
            lim = nspec if nspec else len(cs)
            ch = cs[min(env.vi, lim - 1)]
            if ch.startswith('CLOSURE|'):
                args.append(closure_expr(ch))
            else:
                params.append('a%d: %s' % (i, ch))
                args.append('a%d' % i)
            continue
        s = render(ty, env)
        if i == 0 and nm == 'self':
            recv = s
            params.append('recv: %s' % s)
            continue
        m = re.fullmatch(r'std::ops::(Range|RangeInclusive|RangeFrom|RangeTo|RangeToInclusive)<(u8|u16|u32|u64|usize|i8|i16|i32|i64|isize)>', s)
        if m:
            args.append({'Range': '0..1', 'RangeInclusive': '0..=1', 'RangeFrom': '0..', 'RangeTo': '..1', 'RangeToInclusive': '..=1'}[m.group(1)])
            continue
        if s == 'std::ops::RangeFull':
            args.append('..')
            continue
        params.append('a%d: %s' % (i, s))
        args.append('a%d' % i)
    return params, args, recv, lets

def turbofish(fn_generics, sig, env):
    """Turbofish for the method's own type/const params that the inputs do not mention."""
    need = []
    tps = [p for p in fn_generics['params'] if 'type' in p['kind'] or 'const' in p['kind']]
    if not tps:
        return ''
    if any('type' in p['kind'] and p['kind']['type'].get('is_synthetic') for p in tps):
        # cannot give explicit args together with impl Trait args unless all non-synthetic; give only when needed
        pass
    ins = json.dumps(sig['inputs'])
    missing = False
    for p in tps:
        if 'type' in p['kind'] and p['kind']['type'].get('is_synthetic'):
            continue
        if ('"generic": "%s"' % p['name']) not in ins:
            missing = True
    if not missing:
        return ''
    vals = []
    for p in tps:
        if 'type' in p['kind'] and p['kind']['type'].get('is_synthetic'):
            continue
        v = env.types[p['name']]
        vals.append('_' if v is None or v.startswith('CLOSURE|') else v)
    return '::<' + ', '.join(vals) + '>'

def add_variants(pr, lsig, params, lets, make_call, tf, unsafe):
    """Variants without the turbofish first (as users write them), then with it."""
    for t in ([''] + [tf] if tf else ['']):
        call = make_call(t)
        if unsafe:
            call = 'unsafe { %s }' % call
        v = 'fn __P%s(%s) { %s let _r = %s; }' % (lsig, ', '.join(params), ' '.join(lets), call)
        if v not in pr.variants:
            pr.variants.append(v)

def lifetime_params(generics_list):
    ls = []
    for g in generics_list:
        for p in g['params']:
            if 'lifetime' in p['kind'] and p['name'] not in ls and p['name'] != "'_":
                ls.append(p['name'])
    return ls

def path_expr(ty_str):
    """`Vec<i32>` -> `Vec::<i32>` for use as an expression path; non-path types -> `<T>`."""
    if re.match(r'^[A-Za-z_][\w:]*(<.*>)?$', ty_str) and not ty_str.startswith('dyn '):
        m = re.match(r'^([\w:]+)(<.*>)?$', ty_str)
        if m.group(2):
            return m.group(1) + '::' + m.group(2)
        return m.group(1)
    return '<%s>' % ty_str

PRIMS = {'bool', 'char', 'str', 'u8', 'u16', 'u32', 'u64', 'u128', 'usize', 'i8', 'i16', 'i32', 'i64', 'i128', 'isize',
         'f32', 'f64', 'never', 'unit'}

def self_type_name(t, crate):
    """A display name for the self type of an impl: path of the type or the primitive."""
    if 'primitive' in t:
        return t['primitive']
    if 'resolved_path' in t:
        k, p = pub_of(crate, t['resolved_path']['id'])
        if tuple(p) == ATOMIC:
            return atomic_name(t['resolved_path'])
        return '::'.join(p)
    if 'slice' in t:
        return '[T]'
    if 'array' in t:
        return '[T; N]'
    if 'borrowed_ref' in t:
        return '&' + self_type_name(t['borrowed_ref']['type'], crate)
    if 'raw_pointer' in t:
        return ('*mut ' if t['raw_pointer']['is_mutable'] else '*const ') + self_type_name(t['raw_pointer']['type'], crate)
    if 'tuple' in t:
        return '(..)'
    if 'function_pointer' in t:
        return 'fn(..)'
    if 'dyn_trait' in t:
        return 'dyn ' + '+'.join(x['trait']['path'] for x in t['dyn_trait']['traits'])
    if 'generic' in t:
        return t['generic']
    return '?'

class Probe:
    __slots__ = ('api', 'cat', 'variants', 'since', 'deprecated', 'module')
    def __init__(self, api, cat, since, deprecated, module):
        self.api = api; self.cat = cat; self.variants = []; self.since = since; self.deprecated = deprecated
        self.module = module

def since_of(*its):
    for it in its:
        s = stab(it) if it else None
        if s and s[0] == 'stable':
            return s[1]
    return '?'

def gen_inherent(e, out, skipped):
    c = e['crate']
    im_it = C[c]['index'][e['impl']]
    im = im_it['inner']['impl']
    m = C[c]['index'][e['item']]
    try:
        sname = self_type_name(im['for'], c)
    except Unrenderable as ex:
        skipped[('inherent', str(ex)[:40])] += 1
        return
    if sname.startswith('std::') and not path_ok(sname.split('::')):
        return
    mk = kind(m)
    name = m['name']
    api_name = '%s::%s' % (sname, name)
    module = sname.split('::')[1] if sname.startswith('std::') else 'primitive'
    pr = Probe(api_name, 'method' if mk == 'function' else 'assoc_const', since_of(m, im_it), m.get('deprecation') is not None, module)
    if mk == 'function':
        fn = m['inner']['function']
        gens = [im['generics'], fn['generics']]
    else:
        fn = None
        gens = [im['generics']]
    def self_render(env):
        return render(im['for'], env)
    try:
        envs = envs_for(gens, c, self_render=self_render, defaults=struct_defaults(im['for'], c))
    except Unrenderable as ex:
        skipped[('inherent-env', str(ex)[:40])] += 1
        return
    for env in envs:
        try:
            S = env.self_ty
            ls = lifetime_params(gens)
            lsig = '<%s>' % ', '.join(ls) if ls else ''
            if mk == 'assoc_const':
                body = 'let _ = %s::%s;' % (path_expr(S), name)
                pr.variants.append(('fn __P%s() { %s }' % (lsig, body)))
                continue
            params, args, recv, lets = fn_parts(fn, env)
            tf = turbofish(fn['generics'], fn['sig'], env)
            if recv is not None:
                mk_ = lambda t: 'recv.%s%s(%s)' % (name, t, ', '.join(args))
                add_variants(pr, lsig, params, lets, mk_, tf, fn['header']['is_unsafe'])
            else:
                bare = re.sub(r'<.*>$', '', S) if re.match(r'^[\w:]+<.*>$', S) else None
                if bare and args:
                    add_variants(pr, lsig, params, lets, lambda t: '%s::%s%s(%s)' % (bare, name, t, ', '.join(args)), tf, fn['header']['is_unsafe'])
                mk_ = lambda t: '%s::%s%s(%s)' % (path_expr(S), name, t, ', '.join(args))
                add_variants(pr, lsig, params, lets, mk_, tf, fn['header']['is_unsafe'])
        except Unrenderable as ex:
            skipped[('inherent-render', str(ex)[:40])] += 1
    if pr.variants:
        out.append(pr)

def gen_free(e, out, skipped):
    c = e['crate']
    it = C[c]['index'][e['item']]
    p = e['path']
    k = kind(it)
    api_name = '::'.join(p)
    pr = Probe(api_name, k, since_of(it), it.get('deprecation') is not None, p[1] if len(p) > 1 else '')
    if k in ('constant', 'static'):
        pr.variants.append('fn __P() { let _ = %s; }' % api_name)
        out.append(pr)
        return
    fn = it['inner']['function']
    gens = [fn['generics']]
    try:
        envs = envs_for(gens, c)
    except Unrenderable as ex:
        skipped[('free-env', str(ex)[:40])] += 1
        return
    for env in envs:
        try:
            ls = lifetime_params(gens)
            lsig = '<%s>' % ', '.join(ls) if ls else ''
            params, args, recv, lets = fn_parts(fn, env)
            tf = turbofish(fn['generics'], fn['sig'], env)
            add_variants(pr, lsig, params, lets, lambda t: '%s%s(%s)' % (api_name, t, ', '.join(args)), tf, fn['header']['is_unsafe'])
        except Unrenderable as ex:
            skipped[('free-render', str(ex)[:40])] += 1
    if pr.variants:
        out.append(pr)

def gen_type(e, out, skipped):
    c = e['crate']
    it = C[c]['index'][e['item']]
    p = e['path']
    k = kind(it)
    api_name = '::'.join(p)
    pr = Probe(api_name, k, since_of(it), it.get('deprecation') is not None, p[1] if len(p) > 1 else '')
    inner = it['inner'][k]
    if k == 'trait':
        # a helper bounded by the trait, called with an implementor
        tk = (c, e['item'])
        impls = implementors(tk)
        gens = inner['generics']
        tps = type_params([gens])
        for cand in impls[:3] + (['i32', 'String'] if not impls else []):
            try:
                env = Env(c, lifetimes_static=True, self_ty='X')
                for n, kd in tps:
                    if 'const' in kd:
                        env.types[n] = '2'
                    elif kd.get('default') is not None:
                        env.types[n] = None
                    else:
                        env.types[n] = 'i32'
                args = []
                for n, kd in tps:
                    if env.types[n] is not None:
                        args.append(env.types[n])
                tr = api_name + ('<%s>' % ', '.join(args) if args else '')
                pr.variants.append(need_fn(tr, cand))
            except Unrenderable as ex:
                skipped[('trait', str(ex)[:40])] += 1
        if pr.variants:
            out.append(pr)
        return
    gens = [inner['generics']] if 'generics' in inner else []
    def self_render(env):
        args = []
        for g in gens:
            for prm in g['params']:
                if 'lifetime' in prm['kind']:
                    args.append("'static")
                elif prm['name'] in env.types and env.types[prm['name']] is not None:
                    args.append(env.types[prm['name']])
        return api_name + ('<%s>' % ', '.join(args) if args else '')
    try:
        envs = envs_for(gens, c, self_render=self_render, lifetimes_static=True)
    except Unrenderable as ex:
        skipped[('type-env', str(ex)[:40])] += 1
        return
    for env in envs:
        pr.variants.append('fn __P(_x: Option<&%s>) {}' % env.self_ty)
    if pr.variants:
        out.append(pr)

def gen_variant(e, out, skipped):
    c = e['crate']
    en = C[c]['index'][e['enum']]
    v = C[c]['index'][e['item']]
    p = e['path']
    api_name = '::'.join(p) + '::' + v['name']
    pr = Probe(api_name, 'variant', since_of(v, en), v.get('deprecation') is not None, p[1] if len(p) > 1 else '')
    vk = v['inner']['variant']['kind']
    if vk == 'plain':
        pat = api_name
    elif 'tuple' in vk:
        pat = api_name + '(..)'
    else:
        pat = api_name + ' { .. }'
    gens = [en['inner']['enum']['generics']]
    def self_render(env):
        args = []
        for g in gens:
            for prm in g['params']:
                if 'lifetime' in prm['kind']:
                    args.append("'static")
                elif prm['name'] in env.types and env.types[prm['name']] is not None:
                    args.append(env.types[prm['name']])
        return '::'.join(p) + ('<%s>' % ', '.join(args) if args else '')
    try:
        envs = envs_for(gens, c, self_render=self_render, lifetimes_static=True)
    except Unrenderable as ex:
        skipped[('variant', str(ex)[:40])] += 1
        return
    for env in envs:
        pr.variants.append('fn __P(x: %s) { if let %s = x {} }' % (env.self_ty, pat))
    if pr.variants:
        out.append(pr)

def gen_trait_method(e, out, skipped):
    c = e['crate']
    tr = C[c]['index'][e['trait']]
    m = C[c]['index'][e['item']]
    p = e['path']
    trait_name = '::'.join(p)
    api_name = '%s::%s' % (trait_name, m['name'])
    pr = Probe(api_name, 'trait_method', since_of(m, tr), m.get('deprecation') is not None, p[1] if len(p) > 1 else '')
    fn = m['inner']['function']
    tgens = tr['inner']['trait']['generics']
    tk = (c, e['trait'])
    impls = implementors(tk)
    # Self candidates: table entries for this trait name, then implementors
    fake_bound = [{'trait_bound': {'trait': {'path': p[-1], 'id': int(e['trait']), 'args': None}, 'generic_params': [], 'modifier': 'none'}}]
    for vi in range(3):
        try:
            env0 = Env(c)
            selfc, _ = candidates(fake_bound, env0, c, False)
            selfc = [s for s in selfc if s not in ('i32', 'String', 'u8', 'str', '[i32]')] + impls + ['i32', 'String']
            S = selfc[min(vi, len(selfc) - 1)]
            envs = envs_for([tgens, fn['generics']], c, self_render=lambda env, S=S: S)
            if not envs:
                continue
            env = envs[min(vi, len(envs) - 1)]
            env.self_ty = S
            ls = lifetime_params([tgens, fn['generics']])
            lsig = '<%s>' % ', '.join(ls) if ls else ''
            params, args, recv, lets = fn_parts(fn, env)
            tf = turbofish(fn['generics'], fn['sig'], env)
            targs = []
            for n, kd in type_params([tgens]):
                if env.types.get(n) is not None:
                    targs.append(env.types[n])
            # A dot call can resolve to an inherent method or require a trait import.
            if recv is not None:
                args.insert(0, 'recv')
            trait = trait_name + ('<%s>' % ', '.join(targs) if targs else '')
            mk_ = lambda t: '<%s as %s>::%s%s(%s)' % (S, trait, m['name'], t, ', '.join(args))
            add_variants(pr, lsig, params, lets, mk_, tf, fn['header']['is_unsafe'])
        except Unrenderable as ex:
            skipped[('trait_method', str(ex)[:40])] += 1
    if pr.variants:
        out.append(pr)

UNSIZED = {'str', 'std::path::Path', 'std::ffi::OsStr', 'std::ffi::CStr'}
def unsized(S):
    return S in UNSIZED or S.startswith('dyn ') or bool(re.fullmatch(r'\[[^;]*\]', S))

def need_fn(bound, S):
    q = '?Sized + ' if unsized(S) else ''
    return 'fn __N<X: %s%s>() {}\nfn __P() { __N::<%s>(); }' % (q, bound, S)

def gen_trait_impl(e, out, skipped):
    c = e['crate']
    im_it = C[c]['index'][e['impl']]
    im = im_it['inner']['impl']
    try:
        tk, tp = pub_of(c, im['trait']['id'])
    except Unrenderable as ex:
        skipped[('impl-trait', str(ex)[:40])] += 1
        return
    if not path_ok(tp):
        return
    ti = item(tk)
    if ti and stable_ok(ti) is False:
        return
    try:
        sname = self_type_name(im['for'], c)
    except Unrenderable as ex:
        skipped[('impl-self', str(ex)[:40])] += 1
        return
    if sname.startswith('std::') and not path_ok(sname.split('::')):
        return
    tname = '::'.join(tp)
    # display: trait with its args in generic form, for grouping
    bnd, _ = collect_bounds([im['generics']])
    disp_types = {n: (None if is_alloc_param(n, {'bounds': bnd.get(n, [])}) else n) for n, _ in type_params([im['generics']])}
    try:
        targs_disp = render_args(im['trait'].get('args'), Env(c, types=disp_types, lifetimes_static=True))
        self_disp = render(im['for'], Env(c, types=disp_types, lifetimes_static=True, self_ty='Self'))
    except Unrenderable:
        targs_disp = ''
        self_disp = sname
    api_name = 'impl %s%s for %s' % (tname, targs_disp, self_disp)
    module = sname.split('::')[1] if sname.startswith('std::') else 'primitive'
    pr = Probe(api_name, 'trait_impl', since_of(im_it), False, module)
    def self_render(env):
        return render(im['for'], env)
    try:
        envs = envs_for([im['generics']], c, self_render=self_render, lifetimes_static=True, defaults=struct_defaults(im['for'], c))
    except Unrenderable as ex:
        skipped[('impl-env', str(ex)[:40])] += 1
        return
    for env in envs:
        try:
            S = env.self_ty
            trs = render_path(im['trait'], env)
            v = need_fn(trs, S)
            if v not in pr.variants:
                pr.variants.append(v)
        except Unrenderable as ex:
            skipped[('impl-render', str(ex)[:40])] += 1
    if pr.variants:
        out.append(pr)

def build_entries():
    entries = []
    seen = set()
    for c in api.NAMES:
        idx = C[c]['index']
        for k, it in idx.items():
            if it.get('crate_id') != 0:
                continue
            kd = kind(it)
            if kd != 'impl':
                continue
            im = it['inner']['impl']
            if im['is_synthetic'] or im['blanket_impl'] is not None:
                continue
            if im['trait'] is None:
                for mid in im['items']:
                    m = idx.get(str(mid))
                    if not m or m.get('visibility') != 'public':
                        continue
                    mk = kind(m)
                    if mk not in ('function', 'assoc_const'):
                        continue
                    s = stable_ok(m)
                    if s is None:
                        s = stable_ok(it)
                    if s:
                        entries.append(dict(cat='inherent', crate=c, impl=k, item=str(mid)))
            else:
                if im['is_negative']:
                    continue
                if stable_ok(it):
                    entries.append(dict(cat='trait_impl', crate=c, impl=k))
    for key, paths in PUB.items():
        it = item(key)
        if not it:
            continue
        kd = kind(it)
        if kd not in ('function', 'constant', 'static', 'struct', 'enum', 'union', 'trait', 'type_alias'):
            continue
        if stable_ok(it) is not True:
            continue
        p = best_path(key)
        if not path_ok(p):
            continue
        c, iid = key
        if (c, iid) in seen:
            continue
        seen.add((c, iid))
        cat = {'function': 'free', 'constant': 'free', 'static': 'free'}.get(kd, 'type')
        entries.append(dict(cat=cat, crate=c, item=iid, path=p))
        if kd == 'trait':
            for mid in it['inner']['trait']['items']:
                m = C[c]['index'].get(str(mid))
                if not m or kind(m) != 'function':
                    continue
                ms = stable_ok(m)
                if ms is None:
                    ms = True
                if ms:
                    entries.append(dict(cat='trait_method', crate=c, trait=iid, item=str(mid), path=p))
        if kd == 'enum':
            for vid in it['inner']['enum']['variants']:
                v = C[c]['index'].get(str(vid))
                vs = stable_ok(v)
                if vs is None:
                    vs = True
                if vs:
                    entries.append(dict(cat='variant', crate=c, enum=iid, item=str(vid), path=p))
    return entries

GEN = {'inherent': gen_inherent, 'free': gen_free, 'type': gen_type, 'variant': gen_variant,
       'trait_method': gen_trait_method, 'trait_impl': gen_trait_impl}

if __name__ == '__main__':
    entries = build_entries()
    print('entries', Counter(e['cat'] for e in entries))
    out, skipped = [], Counter()
    for e in entries:
        try:
            GEN[e['cat']](e, out, skipped)
        except Unrenderable as ex:
            skipped[(e['cat'], str(ex)[:40])] += 1
        except Exception as ex:
            skipped[(e['cat'], 'EXC ' + repr(ex)[:60])] += 1
    print('probes', len(out), Counter(p.cat for p in out))
    print('skipped', sum(skipped.values()))
    for k, v in skipped.most_common(40):
        print('  ', v, k)
    plain = [dict(api=p.api, cat=p.cat, variants=p.variants, since=p.since, deprecated=p.deprecated, module=p.module) for p in out]
    save('probes.pkl', plain)
