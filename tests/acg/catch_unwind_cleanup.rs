use std::panic::{catch_unwind, panic_any, resume_unwind};
use std::thread::panicking;

struct Guard(u32);

impl Drop for Guard {
    fn drop(&mut self) {
        println!("drop {} {}", self.0, panicking());
        if self.0 == 2 {
            assert!(catch_unwind(|| panicking()).unwrap());
        }
    }
}

fn explode() {
    let _inner = Guard(2);
    panic!("boom");
}

fn scope(id: u32) {
    let _local = Guard(id);
}

fn main() {
    std::panic::set_hook(Box::new(|_| println!("hook")));
    let _outside = Guard(0);
    let result = catch_unwind(|| {
        let _outer = Guard(1);
        let moved = Guard(3);
        drop(moved);
        scope(4);
        for i in 5..8 {
            let _iteration = Guard(i);
        }
        explode();
    });
    let err = result.unwrap_err();
    println!("err {}", *err.downcast_ref::<&'static str>().unwrap());
    let number = catch_unwind(|| {
        let _guard = Guard(8);
        let err = catch_unwind(|| { panic_any(42u32); }).unwrap_err();
        resume_unwind(err);
    }).unwrap_err();
    println!("number {}", *number.downcast_ref::<u32>().unwrap());
    let value = catch_unwind(|| {
        let _next = Guard(9);
        7u32
    }).unwrap();
    println!("value {value}");
}
