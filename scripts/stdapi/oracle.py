# Stage 3: rustc picks the first variant of each probe that it accepts (oracle.pkl: {probe id: variant}).
# Variants are compiled 300 to a file; a file that fails loses the probes its errors point at and is compiled again,
# and one whose errors point at no probe is split in two.
import os, sys
from concurrent.futures import ProcessPoolExecutor
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from common import body_of, load, run_rustc, save, work, write_file

JOBS = int(os.environ.get('JOBS', '4'))


def settle(units, runner, tag, header, footer):
    """Remove failing units until the rest compiles. Returns (ok keys, {key: (code, message)})."""
    failed, ok, stack, it = {}, [], [list(units)], 0
    os.makedirs(work('oracle'), exist_ok=True)
    while stack:
        cur = stack.pop()
        if not cur:
            continue
        it += 1
        path = work('oracle', '%s_%d.rs' % (tag, it))
        owner = write_file(path, cur, header, footer)
        rc, errs = runner(path)
        if rc == 0 and not errs:
            ok.extend(k for k, _ in cur)
            continue
        hit, unmapped = {}, []
        for ln, code, msg in errs:
            k = owner.get(ln) if ln is not None else None
            if k is None:
                unmapped.append(msg)
            else:
                hit.setdefault(k, (code, msg))
        if hit:
            failed.update(hit)
            stack.append([u for u in cur if u[0] not in hit])
            continue
        if len(cur) == 1:
            failed[cur[0][0]] = (None, unmapped[0] if unmapped else 'rc=%s' % rc)
            continue
        h = len(cur) // 2
        stack.append(cur[:h])
        stack.append(cur[h:])
    return ok, failed


def batch(args):
    bi, items = args   # items: [(probe id, variant, text)]
    units = [((pid, vi), body_of(text, '%d_%d' % (pid, vi))) for pid, vi, text in items]
    return settle(units, run_rustc, 'r%d' % bi, '#![allow(unused, deprecated, invalid_value, unconditional_recursion)]', '')


if __name__ == '__main__':
    probes = load('probes.pkl')
    items = [(pid, vi, v) for pid, p in enumerate(probes) for vi, v in enumerate(p['variants'])]
    batches = list(enumerate(items[i:i + 300] for i in range(0, len(items), 300)))
    valid = {}
    with ProcessPoolExecutor(JOBS) as ex:
        for n, (ok, _failed) in enumerate(ex.map(batch, batches)):
            for pid, vi in ok:
                if pid not in valid or vi < valid[pid]:
                    valid[pid] = vi
            if n % 10 == 0:
                print('rustc batch', n, 'of', len(batches), 'valid probes', len(valid), flush=True)
    save('oracle.pkl', valid)
    print('valid probes', len(valid), 'of', len(probes))
