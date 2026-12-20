# Stage 4: zustc check on each valid probe, one probe to a file (zust.pkl: {probe id: (returncode, errors)}).
# (zust's prelude takes from std what the names in a file need, so a probe is checked alone: next to other probes it
#  can pass when it would not by itself)
import os, sys
from concurrent.futures import ProcessPoolExecutor
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from common import ZUSTC, body_of, load, run_zustc, save, work, write_file

JOBS = int(os.environ.get('JOBS', '4'))


def one(args):
    pid, text = args
    path = work('check', 'p%d.rs' % pid)
    write_file(path, [(pid, body_of(text, str(pid)))], '#![allow(unused)]', 'fn main() {}')
    rc, errs = run_zustc(path)
    return pid, rc, errs


if __name__ == '__main__':
    if not os.path.exists(ZUSTC):
        sys.exit('no zustc at %s (cargo build --release, or set ZUSTC)' % ZUSTC)
    probes, valid = load('probes.pkl'), load('oracle.pkl')
    os.makedirs(work('check'), exist_ok=True)
    res = {}
    with ProcessPoolExecutor(JOBS) as ex:
        args = [(pid, probes[pid]['variants'][vi]) for pid, vi in sorted(valid.items())]
        for n, (pid, rc, errs) in enumerate(ex.map(one, args, chunksize=32)):
            res[pid] = (rc, errs)
            if n % 2000 == 0:
                print('checked', n, 'of', len(args), flush=True)
    save('zust.pkl', res)
    print('failing', sum(1 for rc, e in res.values() if rc != 0 or e), 'of', len(res))
