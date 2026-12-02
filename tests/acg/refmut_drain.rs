// `m.drain(..)` of a RefCell's RefMut, in a closure and not: through `&mut *m`, as `drain` takes `&mut self` (a false
// "cannot borrow as mutable, behind a `&` reference" before, mir/mir_drop_order.rs)
use std::cell::RefCell;
use std::panic;
fn a() {
    let log = panic::AssertUnwindSafe(RefCell::new(vec![1usize]));
    let get = || -> Vec<usize> {
        let mut m = log.0.borrow_mut();
        let n = m.drain(..);
        n.collect()
    };
    println!("{:?}", get());
}
fn b() {
    let log2 = RefCell::new(vec![1usize]);
    let get2 = || -> Vec<usize> {
        let mut m = log2.borrow_mut();
        let n = m.drain(..);
        n.collect()
    };
    println!("{:?}", get2());
}
fn c() {
    let r = RefCell::new(vec![1usize]);
    let mut m = r.borrow_mut();
    let n = m.drain(..);
    let v: Vec<usize> = n.collect();
    println!("{:?}", v);
}
fn main() { a(); b(); c(); }
