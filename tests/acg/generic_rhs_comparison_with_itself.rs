// A comparison impl generic over its right-hand side, `impl<Rhs: AsRef<[u64]> + ?Sized> PartialEq<Rhs> for B`
// (crypto-bigint's BoxedUint): B compares with itself by it, as `b.eq(&b)` and as a derived impl's bound
use std::cmp::Ordering;

#[derive(Clone, Debug, PartialEq, PartialOrd)]
pub struct Odd<T>(T);

#[derive(Clone, Debug)]
pub struct B {
    l: Vec<u64>,
}

impl AsRef<[u64]> for B {
    fn as_ref(&self) -> &[u64] {
        &self.l
    }
}

impl<Rhs: AsRef<[u64]> + ?Sized> PartialEq<Rhs> for B {
    fn eq(&self, o: &Rhs) -> bool {
        self.l.as_slice() == o.as_ref()
    }
}

impl PartialEq<Odd<B>> for B {
    fn eq(&self, o: &Odd<B>) -> bool {
        self.eq(&o.0)
    }
}

impl<Rhs: AsRef<[u64]> + ?Sized> PartialOrd<Rhs> for B {
    fn partial_cmp(&self, o: &Rhs) -> Option<Ordering> {
        self.l.as_slice().partial_cmp(o.as_ref())
    }
}

pub struct Key {
    primes: Vec<Odd<B>>,
    n: B,
}

impl PartialEq for Key {
    fn eq(&self, other: &Self) -> bool {
        self.n == other.n && self.primes == other.primes
    }
}

fn need<T: PartialEq>(a: &T, b: &T) -> bool {
    a == b
}

fn main() {
    let a = B { l: vec![1] };
    let b = B { l: vec![2] };
    let k = Key { primes: vec![Odd(a.clone())], n: b.clone() };
    let j = Key { primes: vec![Odd(a.clone())], n: b.clone() };
    println!("{} {} {} {}", k == j, a.eq(&b), a.ne(&a), a == Odd(a.clone()));
    println!("{} {} {}", a.eq(&[1u64][..]), a == vec![1u64], need(&a, &a));
    println!("{:?} {} {}", a.partial_cmp(&b), a < b, Odd(a.clone()) < Odd(b.clone()));
    println!("{} {}", vec![Odd(a.clone())] < vec![Odd(b.clone())], vec![a.clone()] == vec![a]);
}
