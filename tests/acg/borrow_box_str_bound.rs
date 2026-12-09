// `(*k).borrow() == key` of a `K: Borrow<Q>` with K = Box<str>: std's Borrow impls by the bound, not the str's
// methods through the Box (cc's VecMap through its `insert`)
use std::borrow::Borrow;

fn find<K: Borrow<Q>, Q: PartialEq + ?Sized>(ks: &[K], key: &Q) -> bool {
    for k in ks {
        if (*k).borrow() == key {
            return true;
        }
    }
    false
}

fn has<K: PartialEq>(ks: &[K], key: K) -> bool {
    find(ks, &key)
}

fn main() {
    let bs: Vec<Box<str>> = vec!["x".into(), "yz".into()];
    println!("{}", has(&bs, "y".into()));
    println!("{}", has(&bs, "yz".into()));
    println!("{}", find(&bs, "x"));
    println!("{}", find(&bs, "q"));
    let b: Box<str> = "abc".into();
    let s: &str = b.borrow();
    println!("{} {}", s, s.len());
}
