use std::sync::atomic::{AtomicPtr, Ordering};

type Raw = *mut ();

fn first(x: i32) -> i32 {
    x + 10
}

fn second(x: i32) -> i32 {
    x * 2
}

const NEXT: Raw = second as fn(i32) -> i32 as Raw;
static mut TABLE: [Raw; 2] = [first as Raw, NEXT];
static DISPATCH: AtomicPtr<()> = AtomicPtr::new(first as Raw);

fn invoke(p: Raw, x: i32) -> i32 {
    let f: fn(i32) -> i32 = unsafe { std::mem::transmute(p) };
    f(x)
}

fn main() {
    println!("{}", invoke(DISPATCH.load(Ordering::Relaxed), 3));
    let x = unsafe { TABLE[1] };
    println!("{}", invoke(x, 4));
}
