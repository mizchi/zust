#![allow(deprecated)]

// `std::sync::ONCE_INIT` by its full path, as num_cpus writes it, in a static of a function and of the crate.
use std::sync::Once;
use std::sync::atomic::{AtomicUsize, Ordering};

static CPUS: AtomicUsize = ::std::sync::atomic::ATOMIC_USIZE_INIT;
static GLOBAL: Once = std::sync::ONCE_INIT;

fn init() {
    CPUS.fetch_add(2, Ordering::Release);
}

fn cpus() -> Option<usize> {
    static ONCE: Once = ::std::sync::ONCE_INIT;
    ONCE.call_once(init);
    let n = CPUS.load(Ordering::Acquire);
    if n > 0 { Some(n) } else { None }
}

fn main() {
    println!("{:?} {:?}", cpus(), cpus());
    let mut runs = 0;
    GLOBAL.call_once(|| runs += 1);
    GLOBAL.call_once(|| runs += 1);
    let local = std::sync::ONCE_INIT;
    println!("{runs} {}", local.is_completed());
    local.call_once(|| runs += 10);
    println!("{runs} {} {}", local.is_completed(), GLOBAL.is_completed());
}
