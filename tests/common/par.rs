//! A test's cases on every core: each case builds and runs programs, and one at a time they take most of
//! `cargo test`'s time. Results come back in the order of the cases.
//! (Included with `#[path = "common/par.rs"] mod par;`: files under tests/common are not test targets of their own.)

use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

pub fn par_map<T: Sync, R: Send>(items: &[T], f: impl Fn(&T) -> R + Sync) -> Vec<R> {
    let n = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(2).min(items.len()).max(1);
    let next = AtomicUsize::new(0);
    let out: Mutex<Vec<(usize, R)>> = Mutex::new(Vec::with_capacity(items.len()));
    std::thread::scope(|s| {
        for _ in 0..n {
            s.spawn(|| {
                loop {
                    let i = next.fetch_add(1, Ordering::Relaxed);
                    let Some(t) = items.get(i) else { break };
                    let r = f(t);
                    out.lock().unwrap().push((i, r));
                }
            });
        }
    });
    let mut out = out.into_inner().unwrap();
    out.sort_by_key(|r| r.0);
    out.into_iter().map(|r| r.1).collect()
}

/// Part `k` (from 0) of `n` of the cases: every n-th, from the k-th, so that each part has as many of every directory
/// (and of the slow and the fast cases) as the others
#[allow(dead_code)]
pub fn part<T>(items: Vec<T>, k: usize, n: usize) -> Vec<T> {
    items.into_iter().enumerate().filter(|(i, _)| i % n == k).map(|(_, t)| t).collect()
}

/// Part `k` (from 0)'s share of a least count `total` for all `n` parts: the shares add up to `total` (the first
/// `total % n` parts take one more), so that every part reaching its share is all of them reaching `total`
#[allow(dead_code)]
pub fn share(total: usize, k: usize, n: usize) -> usize {
    total / n + usize::from(k < total % n)
}

/// `shards!(run; part_1, part_2, ...)`: one test for each name, the k-th of n calling `run(k, n)` (k from 0).
///
/// A test whose cases take minutes on every core is split into parts (`par::part`), each a test of its own: they run
/// beside the other tests as the others do, the longest test no longer decides when a run ends, and CI's partitions
/// (`cargo nextest run --partition slice:m/n`) get as many parts each. Declared in a module named after the test, so
/// that `cargo test NAME` still runs all of it.
#[allow(unused_macros)]
macro_rules! shards {
    (@part $run:path, $n:expr, $k:expr;) => {};
    (@part $run:path, $n:expr, $k:expr; $name:ident $(, $rest:ident)*) => {
        #[test]
        fn $name() {
            $run($k, $n)
        }
        $crate::par::shards!(@part $run, $n, $k + 1; $($rest),*);
    };
    ($run:path; $($name:ident),+ $(,)?) => {
        $crate::par::shards!(@part $run, [$(stringify!($name)),+].len(), 0; $($name),+);
    };
}
#[allow(unused_imports)]
pub(crate) use shards;
