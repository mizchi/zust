// A struct with an unsized tail, coerced: the other type arguments are the coerced value's, and an integer literal's
// type comes from them. `w.put(1u8)` of a `Box<W<_, dyn Obs>>` made with `a: 1` makes the field's literal a u8, and
// `let q: Box<P<u8, W<u16, dyn Obs>>> = mk(n)` makes n a u8, so `wrapping_sub` wraps at 256.
trait Obs {
    fn n(&self) -> u32;
}

struct S;

impl Obs for S {
    fn n(&self) -> u32 {
        3
    }
}

struct W<A, T: ?Sized> {
    a: A,
    t: T,
}

impl<A: Copy + std::fmt::Debug, T: ?Sized + Obs> W<A, T> {
    fn put(&self, x: A) -> A {
        x
    }
}

struct P<A, X: ?Sized> {
    a: A,
    x: X,
}

fn mk<A>(a: A) -> Box<P<A, W<u16, S>>> {
    Box::new(P { a, x: W { a: 1, t: S } })
}

fn main() {
    let w: Box<W<_, dyn Obs>> = Box::new(W { a: 1, t: S });
    let r = w.put(1u8);
    println!("{:?} {:?} {}", r, w.a.wrapping_sub(2), w.t.n());
    let n = 0;
    let q: Box<P<u8, W<u16, dyn Obs>>> = mk(n);
    println!("{} {} {} {}", q.a, q.x.a, q.x.t.n(), n.wrapping_sub(1));
}
