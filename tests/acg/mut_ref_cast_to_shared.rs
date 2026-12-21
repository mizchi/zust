// `x as &T` with x: &mut T is the coercion of a mutable reference to a shared one, a reborrow
// (curve25519-dalek 5.1.0's `(self as &EdwardsPoint) + rhs` in `add_assign`, subtle 2.6.1's `self as &T`)
use std::ops::Add;

#[derive(Clone, Copy, Debug)]
struct P(u32);
impl<'a, 'b> Add<&'b P> for &'a P {
    type Output = P;
    fn add(self, o: &'b P) -> P { P(self.0 + o.0) }
}
impl P {
    fn add_assign(&mut self, o: &P) { *self = (self as &P) + o; }
}

fn len(r: &mut Vec<u8>) -> usize {
    let shared = r as &Vec<u8>;
    shared.len()
}

fn main() {
    let mut p = P(1);
    p.add_assign(&P(2));
    println!("{:?}", p);
    let mut v = vec![1u8];
    println!("{}", len(&mut v));
    v.push(2);
    let mut x = 1;
    let r = &mut x;
    let s = r as &_;
    println!("{s} {v:?}");
    *r = 3;
    println!("{x}");
}
