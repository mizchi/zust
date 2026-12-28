// A projection of a trait whose arguments are left out is that of its default arguments, `<A as Add>::Output` of
// `Add<A>` beside `impl Add<B> for A`, whatever the order of the impls: of std's operators and of the program's
// traits, for a known type and for a parameter.
use std::ops::{Add, Mul};
trait N {
    const N: usize;
}
struct A;
struct B;
struct C;
struct D;
impl N for A {
    const N: usize = 1;
}
impl N for B {
    const N: usize = 2;
}
impl N for C {
    const N: usize = 3;
}
impl N for D {
    const N: usize = 4;
}
impl Add<B> for A {
    type Output = B;
    fn add(self, _: B) -> B {
        B
    }
}
impl Add for A {
    type Output = C;
    fn add(self, _: A) -> C {
        C
    }
}
impl Add<C> for A {
    type Output = D;
    fn add(self, _: C) -> D {
        D
    }
}
impl Mul<A> for B {
    type Output = A;
    fn mul(self, _: A) -> A {
        A
    }
}
impl Mul<B> for B {
    type Output = D;
    fn mul(self, _: B) -> D {
        D
    }
}
trait Join<R = Self> {
    type Out;
}
impl Join<B> for A {
    type Out = B;
}
impl Join for A {
    type Out = C;
}
trait Pair<R = B> {
    type Out;
}
impl Pair<A> for A {
    type Out = A;
}
impl Pair for A {
    type Out = D;
}
fn g<T: Add<Output: N>>() -> usize {
    <T as Add>::Output::N
}
fn g2<T: Add + Add<B>>() -> usize
where
    <T as Add>::Output: N,
    <T as Add<B>>::Output: N,
{
    <T as Add>::Output::N * 10 + <T as Add<B>>::Output::N
}
fn h<T: Join<Out: N>>() -> usize {
    <T as Join>::Out::N
}
fn main() {
    println!(
        "{} {} {}",
        <<A as Add>::Output as N>::N,
        <<A as Add<B>>::Output as N>::N,
        <<A as Add<C>>::Output as N>::N
    );
    println!("{} {}", <<B as Mul>::Output as N>::N, <<B as Mul<A>>::Output as N>::N);
    println!("{} {}", <<A as Join>::Out as N>::N, <<A as Join<B>>::Out as N>::N);
    println!("{} {}", <<A as Pair>::Out as N>::N, <<A as Pair<A>>::Out as N>::N);
    println!("{} {} {}", g::<A>(), g2::<A>(), h::<A>());
}
