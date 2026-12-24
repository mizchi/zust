// `==` of a type with another fn named `eq` beside its PartialEq impl (crypto-bigint's associated
// `SignedInt::eq(a: &Self, b: &Self) -> Choice`, or an inherent `eq(&self, ..) -> Choice`): PartialEq's eq
#[derive(Clone, Copy, Debug)]
pub struct Choice(u8);
impl Choice {
    pub const fn to_bool(self) -> bool { self.0 != 0 }
}
#[derive(Clone, Copy, Debug)]
pub struct S<const N: usize> { m: [u64; N] }
impl<const N: usize> S<N> {
    pub const fn eq(a: &Self, b: &Self) -> Choice { Choice((a.m[0] == b.m[0]) as u8) }
}
impl<const N: usize> PartialEq<u64> for S<N> {
    fn eq(&self, _other: &u64) -> bool { false }
}
impl<const N: usize> PartialEq for S<N> {
    fn eq(&self, other: &Self) -> bool { Self::eq(self, other).to_bool() }
}
impl<const N: usize> Eq for S<N> {}
#[derive(Debug, PartialEq, Eq)]
enum E { A(S<1>), B }
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct D { m: u8 }
impl D {
    pub fn eq(&self, b: &Self) -> Choice { Choice((self.m != b.m) as u8) }
}
fn main() {
    let a = S::<1> { m: [1] };
    let b = S::<1> { m: [1] };
    let c = S::<1> { m: [2] };
    println!("{} {} {} {}", a == b, a == c, a == 5u64, S::eq(&a, &c).to_bool());
    println!("{} {}", E::A(a) == E::A(c), E::A(a) == E::B);
    println!("{} {} {}", vec![a, c] == vec![a, c], (a, 1) == (b, 1), Some(a) == None);
    assert_eq!(a, b);
    assert_ne!(a, c);
    let x = D { m: 1 };
    let y = D { m: 2 };
    println!("{} {} {:?} {}", x == x, x == y, x.eq(&x), [x, y] == [x, y]);
}
