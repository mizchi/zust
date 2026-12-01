#![allow(deprecated)]

use core::sync::atomic::{self, spin_loop_hint as spin, AtomicUsize, Ordering};

fn run(f: fn()) {
    f();
}

mod own {
    pub mod atomic {
        pub fn spin_loop_hint() -> u32 { 20 }
    }
}

fn main() {
    atomic::spin_loop_hint();
    std::sync::atomic::spin_loop_hint();
    core::hint::spin_loop();
    run(spin);
    run(core::sync::atomic::spin_loop_hint);
    let counter = AtomicUsize::new(2);
    while counter.fetch_sub(1, Ordering::Relaxed) != 0 {
        atomic::spin_loop_hint();
    }
    println!("{}", own::atomic::spin_loop_hint() + 22);
}
