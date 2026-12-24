// A `Box<str>` / `Box<[T]>` hashes as its referent, as std's `impl Hash for Box<T>`: by a method call, in a generic
// body, and as a derived Hash's field (gimli's `Operation::ImplicitValue(Box<[u8]>)`).
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
enum Op {
    C(u32, Box<[u8]>),
    V(Box<[u8]>),
    N,
}

#[derive(Hash)]
struct S(Vec<u8>, Box<str>);

fn h<T: Hash + ?Sized>(t: &T) -> u64 {
    let mut s = DefaultHasher::new();
    t.hash(&mut s);
    s.finish()
}

fn main() {
    let a = Op::V(vec![1u8, 2].into_boxed_slice());
    let b = Op::V(Box::new([1u8, 2]));
    let c = Op::C(3, Box::new([]));
    println!("{} {} {}", h(&a) == h(&b), h(&a) == h(&c), h(&Op::N) == h(&Op::N));
    let bx: Box<[u8]> = Box::new([1, 2]);
    println!("{} {}", h(&bx) == h(&vec![1u8, 2]), h(&bx) == h(&[1u8, 2][..]));
    let bs: Box<str> = "ab".into();
    let mut st = DefaultHasher::new();
    bs.hash(&mut st);
    println!("{} {}", st.finish(), h(&bs) == h("ab"));
    println!("{}", h(&S(vec![1], "a".into())) == h(&S(vec![1], "a".into())));
    println!("{}", h(&S(vec![1], "a".into())) == h(&S(vec![1], "b".into())));
}
