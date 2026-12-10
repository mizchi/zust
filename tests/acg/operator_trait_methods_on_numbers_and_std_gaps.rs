// An operator trait's method on a number is the number's type, so a method of the number can follow it
// (rustc-hash's `self.hash.rotate_left(5).bitxor(i).wrapping_mul(K)`); DebugTuple::finish_non_exhaustive and
// String::as_ptr (wgpu's dependencies)
use std::ops::{Add, BitXor, Shl};
use std::fmt;

const K: usize = 0xf1357aea2e62a9c5;

fn hash(h: usize, i: usize) -> usize {
    h.rotate_left(5).bitxor(i).wrapping_mul(K)
}

struct M(u8);
impl fmt::Debug for M {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("M").field(&self.0).finish_non_exhaustive()
    }
}
struct E;
impl fmt::Debug for E {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("E").finish_non_exhaustive()
    }
}

fn main() {
    println!("{}", hash(3, 7));
    let (a, b): (u32, u32) = (5, 6);
    println!("{} {} {}", a.add(b).max(3), a.add(b).count_ones(), a.shl(4u32).leading_zeros());
    let s = String::from("abc");
    println!("{}", unsafe { *s.as_ptr() });
    println!("{:?} {:?}", M(4), E);
    println!("{:#?}", M(4));
}
