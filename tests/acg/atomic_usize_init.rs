#![allow(deprecated)]

use std::sync::atomic::{ATOMIC_USIZE_INIT, AtomicUsize, Ordering};

static COUNTER: AtomicUsize = ATOMIC_USIZE_INIT;
static OTHER: AtomicUsize = std::sync::atomic::ATOMIC_USIZE_INIT;

fn main() {
    println!("{} {}", COUNTER.fetch_add(5, Ordering::Relaxed), OTHER.load(Ordering::Relaxed));
    let fresh: AtomicUsize = core::sync::atomic::ATOMIC_USIZE_INIT;
    println!("{} {} {}", COUNTER.load(Ordering::Relaxed), OTHER.load(Ordering::Relaxed), fresh.load(Ordering::Relaxed));
}
