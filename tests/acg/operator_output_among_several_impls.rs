// `T::Output`, `Self::Output` and `<T as Add>::Output` of a type with several impls of an operator: in signatures,
// bodies, a trait's provided fns, fields and aliases.
use std::fmt::Debug;
use std::ops::{Add, Mul};
#[derive(Clone, Copy, Debug, PartialEq)]
struct A(i32);
#[derive(Clone, Copy, Debug, PartialEq)]
struct B(i64);
impl Add<i32> for A {
    type Output = B;
    fn add(self, o: i32) -> B {
        B(self.0 as i64 + o as i64)
    }
}
impl Add<B> for A {
    type Output = u8;
    fn add(self, o: B) -> u8 {
        (self.0 as i64 + o.0) as u8
    }
}
impl Add for A {
    type Output = A;
    fn add(self, o: A) -> A {
        A(self.0 + o.0)
    }
}
impl Mul for A {
    type Output = B;
    fn mul(self, o: A) -> B {
        B(self.0 as i64 * o.0 as i64)
    }
}
impl Mul<i32> for A {
    type Output = A;
    fn mul(self, o: i32) -> A {
        A(self.0 * o)
    }
}
fn sum<T: Add + Copy>(a: T, b: T) -> T::Output {
    a + b
}
fn sum2<T: Add + Copy>(a: T, b: T) -> <T as Add>::Output {
    let r: T::Output = a + b;
    r
}
fn sum3<T>(a: T, b: T) -> T::Output
where
    T: Add + Copy,
    T::Output: Debug,
{
    let r: <T as Add>::Output = a + b;
    println!("{:?}", r);
    r
}
fn keep<T: Add<Output = T> + Copy>(a: T, b: T) -> T {
    let r: <T as Add>::Output = a + b;
    r + b
}
fn mixed<T: Add + Add<i32> + Copy>(a: T, b: T) -> (<T as Add>::Output, <T as Add<i32>>::Output) {
    (a + b, a + 7)
}
trait Twice: Add + Copy {
    fn twice(self) -> Self::Output {
        self + self
    }
    fn twice2(self) -> <Self as Add>::Output {
        let r: Self::Output = self + self;
        r
    }
}
impl Twice for A {}
impl Twice for i32 {}
struct Holder<T: Add>(<T as Add>::Output);
struct Holder2<T: Mul>(T::Output);
type Sum<T> = <T as Add>::Output;
fn alias<T: Add>(a: T, b: T) -> Sum<T> {
    a + b
}
fn main() {
    println!("{:?} {:?} {:?}", sum(A(1), A(2)), sum2(A(3), A(4)), sum3(A(5), A(6)));
    println!("{:?} {:?}", keep(A(1), A(2)), mixed(A(1), A(2)));
    println!("{:?} {:?} {:?}", sum(1, 2), sum2(3.5, 4.0), keep(5u8, 6));
    println!("{:?} {:?} {} {}", A(4).twice(), A(5).twice2(), 6.twice(), 7.twice2());
    let h = Holder::<A>(A(9));
    let h2 = Holder2::<A>(A(3) * A(4));
    println!("{:?} {:?} {}", h.0, h2.0, Holder::<u8>(3).0);
    println!("{:?} {}", alias(A(1), A(1)), alias(2u64, 3));
    let v: Sum<A> = A(1) + A(8);
    println!("{:?} {:?} {:?}", v, A(1) + 2, A(1) + B(2));
}
