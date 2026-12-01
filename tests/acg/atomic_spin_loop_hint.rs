#![allow(deprecated)]

use core::sync::atomic::{spin_loop_hint as spin, AtomicUsize, Ordering};

fn run(f: fn()) {
    f();
}

mod atomic {
    pub fn spin_loop_hint() -> u32 { 7 }
}

mod own {
    pub mod atomic {
        pub fn spin_loop_hint() -> u32 { 20 }
    }
}

fn main() {
    println!("{}", atomic::spin_loop_hint());
    imported();
    through_glob();
    local_items();
}

fn imported() {
    use core::sync::atomic::{self};
    atomic::spin_loop_hint();
    std::sync::atomic::spin_loop_hint();
    run(spin);
    run(core::sync::atomic::spin_loop_hint);
    let counter = AtomicUsize::new(2);
    while counter.fetch_sub(1, Ordering::Relaxed) != 0 {
        atomic::spin_loop_hint();
    }
    println!("{}", own::atomic::spin_loop_hint() + 22);
}

fn through_glob() {
    use std::sync::atomic::*;
    run(spin_loop_hint);
    {
        fn spin_loop_hint() -> u32 { 9 }
        assert_eq!(spin_loop_hint(), 9);
    }
}


fn local_items() {
    use std::sync::*;
    use std::sync::atomic::*;
    {
        mod atomic { pub fn spin_loop_hint() -> u32 { 11 } }
        struct spin_loop_hint;
        let _: spin_loop_hint = spin_loop_hint;
        assert_eq!(atomic::spin_loop_hint(), 11);
    }
}
