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

/// The cases of shard `k` of `n`: every n-th case from the k-th. A test of a few hundred programs is split into `n`
/// tests of its own (`shard_tests!`), so that nextest can run them on several CI jobs at once (`--partition`), where
/// one test would decide how long the slowest job takes.
#[allow(dead_code)]
pub fn shard<T>(items: Vec<T>, k: usize, n: usize) -> Vec<T> {
    items.into_iter().enumerate().filter(|(i, _)| i % n == k).map(|(_, t)| t).collect()
}

/// `shard_tests!(f, 8, name_0, name_1, ..)`: tests that call `f(k, 8)` for shard k. A shard is held to its part of the
/// whole test's least number of cases that must pass, with room for an uneven split (`enough`).
#[allow(unused_macros)]
macro_rules! shard_tests {
    ($f:ident, $n:literal, $($t:ident),+ $(,)?) => {
        shard_tests!(@each $f, $n, 0usize, $($t),+);
    };
    (@each $f:ident, $n:literal, $k:expr, $t:ident $(, $rest:ident)*) => {
        #[test]
        fn $t() {
            $f($k, $n)
        }
        shard_tests!(@each $f, $n, $k + 1, $($rest),*);
    };
    (@each $f:ident, $n:literal, $k:expr,) => {};
}

/// Whether `ok` cases are enough for one of `n` shards of a test that needs `min` in all: 80% of an even share
#[allow(dead_code)]
pub fn enough(ok: usize, min: usize, n: usize) -> bool {
    ok * n * 5 >= min * 4
}
