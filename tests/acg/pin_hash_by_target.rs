// A Pin compares and hashes what its pointer points to, and formats and clones as its pointer does: a `Pin<Q>` of a
// pointer type of the program's with `Deref<Target = u8>` is Hash, Eq and Ord without Q, through a derive, a call
// of `hash` and a bound (#2242's review)
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::ops::Deref;
use std::pin::Pin;
use std::rc::Rc;

struct Q(u8);
impl Deref for Q {
    type Target = u8;
    fn deref(&self) -> &u8 {
        &self.0
    }
}

// (a pointer with a Hash of its own: the Pin hashes and compares its target, not the pointer)
struct R(u8);
impl Deref for R {
    type Target = u8;
    fn deref(&self) -> &u8 {
        &self.0
    }
}
impl Hash for R {
    fn hash<H: Hasher>(&self, state: &mut H) {
        99u8.hash(state);
    }
}

#[derive(Hash, PartialEq, Eq, PartialOrd, Ord)]
struct S(Pin<Q>);

#[derive(Hash, PartialEq, Eq, Debug, Clone)]
struct T(Pin<Box<u8>>, Pin<Rc<String>>, Pin<&'static str>);

fn h<X: Hash>(x: &X) -> u64 {
    let mut s = DefaultHasher::new();
    x.hash(&mut s);
    s.finish()
}

fn main() {
    let a = S(Pin::new(Q(3)));
    let b = S(Pin::new(Q(4)));
    println!("{} {} {} {}", a == b, a < b, a.cmp(&b) == std::cmp::Ordering::Less, h(&a) == h(&3u8));
    let p = Pin::new(Q(5));
    let mut s = DefaultHasher::new();
    p.hash(&mut s);
    println!("{} {}", s.finish() == h(&5u8), h(&p) == h(&5u8));
    let t = T(Box::pin(7), Pin::new(Rc::new("x".to_string())), Pin::new("y"));
    println!("{:?} {} {}", t.clone(), t == t.clone(), h(&t.0) == h(&7u8));
    let r = Pin::new(R(6));
    println!("{} {} {}", h(&r) == h(&6u8), h(&r) == h(&R(6)), r == Pin::new(R(6)));
}
