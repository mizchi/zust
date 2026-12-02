// A call path through a std module names std's fn, also where the program has a fn of that name: `mpsc::channel()`
// next to a `fn channel()`, `mem::swap(..)` next to a `fn swap()` (span/send-is-not-static-std-sync-2.rs)
use std::mem;
use std::sync::mpsc;

fn channel() -> u32 {
    let (tx, rx) = mpsc::channel();
    tx.send(41u32).unwrap();
    rx.recv().unwrap() + 1
}

fn swap() -> (i32, i32) {
    let mut a = 1;
    let mut b = 2;
    mem::swap(&mut a, &mut b);
    (a, b)
}

fn main() {
    println!("{}", channel());
    let (a, b) = swap();
    println!("{a} {b}");
    let r = std::cell::RefCell::new(vec![1]);
    let (x, y) = {
        let mut p = 3;
        let mut q = 4;
        mem::swap(&mut p, &mut q);
        (p, q)
    };
    r.borrow_mut().push(x * 10 + y);
    println!("{:?}", r.borrow());
}
