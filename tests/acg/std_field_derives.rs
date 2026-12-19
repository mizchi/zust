// Derives over std field types that std's impls cover, and std's value wrappers through generic bounds: Default of a
// struct holding a Mutex, OnceCell, atomic, Weak and Reverse; PartialEq / Eq of one holding a OnceCell; a
// ManuallyDrop of a Copy value copied by a move; `()` compared, ordered and defaulted inside Option and Result; and
// Reverse ordering what it holds the reverse way
use std::cell::OnceCell;
use std::cmp::{Ordering, Reverse};
use std::mem::ManuallyDrop;
use std::rc::Weak;
use std::sync::atomic::{AtomicU8, Ordering as AtOrd};
use std::sync::Mutex;

#[derive(Default)]
struct Held {
    m: Mutex<u8>,
    o: OnceCell<u8>,
    a: AtomicU8,
    w: Weak<String>,
    r: Reverse<u8>,
}

#[derive(PartialEq, Eq)]
struct Once {
    n: u8,
    c: OnceCell<u8>,
}

fn e<T: Eq>(a: &T, b: &T) -> bool { a == b }
fn o<T: Ord>(a: &T, b: &T) -> Ordering { a.cmp(b) }
fn d<T: Default>() -> T { T::default() }
fn copy_twice<T: Copy>(x: T) -> (T, T) { (x, x) }

fn main() {
    let h = Held::default();
    println!("{} {:?} {} {} {}", *h.m.lock().unwrap(), h.o.get(), h.a.load(AtOrd::SeqCst), h.w.upgrade().is_none(), h.r.0);

    let a = Once { n: 1, c: OnceCell::new() };
    let b = Once { n: 1, c: OnceCell::new() };
    let _ = b.c.set(3);
    let c = Once { n: 1, c: OnceCell::new() };
    println!("{} {} {}", a == c, a == b, e(&a, &c));

    let m = ManuallyDrop::new(7u8);
    let n = m;
    let k = m;
    let (p, q) = copy_twice(m);
    println!("{} {} {} {}", *n, *k, *p, *q);

    let u: Option<()> = Some(());
    let r: Result<(), ()> = Err(());
    println!("{} {:?} {:?} {:?}", e(&u, &Some(())), o(&u, &None), o(&r, &Ok(())), d::<Option<()>>());

    let mut v = Vec::from([Reverse(1u8), Reverse(3), Reverse(2)]);
    v.sort();
    println!("{:?} {:?}", v.iter().map(|x| x.0).collect::<Vec<_>>(), o(&Reverse(1u8), &Reverse(2)));
}
