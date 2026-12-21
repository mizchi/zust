use std::ops::{Add, AddAssign, Mul};

#[derive(Debug)]
struct C<T> {
    re: T,
    im: T,
}

impl<T> C<T> {
    fn new(re: T, im: T) -> Self {
        C { re, im }
    }
}

impl Add<C<u32>> for u32 {
    type Output = C<u32>;

    fn add(self, other: C<u32>) -> C<u32> {
        C::new(self + other.re, other.im)
    }
}

impl Mul<C<u32>> for u32 {
    type Output = C<u32>;
    fn mul(self, other: C<u32>) -> C<u32> {
        C::new(self * other.re, other.im)
    }
}
impl Add<C<u32>> for &u32 {
    type Output = C<u32>;
    fn add(self, other: C<u32>) -> C<u32> {
        C::new(*self + other.re, other.im)
    }
}
impl AddAssign<C<u32>> for u32 {
    fn add_assign(&mut self, rhs: C<u32>) {
        *self += rhs.re + rhs.im;
    }
}
impl Add<C<u64>> for u64 {
    type Output = C<u64>;
    fn add(self, rhs: C<u64>) -> C<u64> {
        C::new(self + rhs.re, rhs.im)
    }
}

fn main() {
    let c = C::new(2, 3);
    println!("{:?}", 1u32 + c);
    println!("{:?}", 1u32 + C::new(2, 3));
    println!("{:?}", 1u32 + C { re: 2, im: 3 });
    println!("{:?}", 1u32 * C::new(2, 3));
    println!("{:?}", 1u64 + C::new(2, 3));
    println!("{:?}", &1u32 + C::new(2, 3));
    println!("{:?}", 1 + C::new(2u32, 3));
    let mut x = 1u32;
    x += C::new(2, 3);
    println!("{}", x);
}
