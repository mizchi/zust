// `m as &T` of an `m: &mut T`: a coercion cast, a shared reborrow of `*m` that leaves m usable after it
// (curve25519-dalek 5.1's `*self = (self as &EdwardsPoint) + rhs` in `add_assign`, subtle 2.6's `self as &T`)
use std::ops::{Add, AddAssign};

#[derive(Clone, Copy, Debug, PartialEq)]
struct P(u32);

impl<'a, 'b> Add<&'b P> for &'a P {
    type Output = P;
    fn add(self, o: &'b P) -> P {
        P(self.0 + o.0)
    }
}

impl<'b> AddAssign<&'b P> for P {
    fn add_assign(&mut self, o: &'b P) {
        *self = (self as &P) + o;
    }
}

fn first(v: &mut Vec<u32>) -> u32 {
    let r = v as &Vec<u32>;
    let n = r[0] + r.len() as u32;
    v.push(n);
    n
}

fn eq_of<T: PartialEq>(a: &mut T, b: &T) -> bool {
    (a as &T) == b
}

fn main() {
    let mut p = P(1);
    p += &P(2);
    p += &P(4);
    println!("{:?}", p);
    let mut v = vec![5, 6];
    println!("{} {:?}", first(&mut v), v);
    let mut q = P(7);
    println!("{} {}", eq_of(&mut q, &P(7)), eq_of(&mut q, &p));
}
