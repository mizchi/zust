// An over-aligned value in an Rc or an Arc lands at its alignment, and slices join in a program that writes no name
// of a growable array
use std::rc::Rc;
use std::sync::Arc;

#[repr(align(4096))]
struct Page(u8);

#[repr(align(64))]
#[derive(Debug)]
struct Line(u32);

fn at<T>(p: &T, n: usize) -> bool {
    p as *const T as usize % n == 0
}

fn main() {
    // (Rc::new, Arc::new and Rc::from allocate at the value's alignment, past malloc's 16)
    let a = Rc::new(Page(1));
    let b = Arc::new(Page(2));
    let c: Rc<Page> = Rc::from(Page(3));
    let d = Arc::new(Line(4));
    let w = Rc::downgrade(&a);
    println!("{} {} {} {}", at(&*a, 4096), at(&*b, 4096), at(&*c, 4096), at(&*d, 64));
    println!("{} {} {} {:?}", a.0 + b.0 + c.0, w.upgrade().is_some(), Rc::strong_count(&a), d);
    drop(a);
    println!("{} {:?}", w.upgrade().is_none(), Arc::try_unwrap(d).map(|l| l.0));

    // (the join of slices by an element or a slice)
    let s: &[&[u8]] = &[b"ab", b"c"];
    println!("{:?} {:?}", s.join(&0u8), s.join(&b"--"[..]));
}
