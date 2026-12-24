use std::ops::{Shl, Sub};
struct End;
struct Bit;
struct Zero;
struct N<A, B>(A, B);
trait Unsigned {
    const VALUE: usize;
    fn value() -> usize {
        Self::VALUE
    }
}
impl Unsigned for End {
    const VALUE: usize = 0;
}
impl<A: Unsigned> Unsigned for N<A, Zero> {
    fn value() -> usize {
        Self::VALUE
    }
    const VALUE: usize = 2 * A::VALUE;
}
impl<A: Unsigned> Unsigned for N<A, Bit> {
    const VALUE: usize = 2 * A::VALUE + 1;
}
type One = N<End, Bit>;
type Five = N<N<One, Zero>, Bit>;
type Left<A, B> = <A as Shl<B>>::Output;
type Dec<A> = <A as Sub<Bit>>::Output;
impl<A, B> Sub<Zero> for N<A, B> {
    type Output = Self;
    fn sub(self, _: Zero) -> Self {
        self
    }
}
impl<A, B, U: Unsigned> Sub<U> for N<A, B> {
    type Output = Self;
    fn sub(self, _: U) -> Self {
        self
    }
}
impl Sub<Bit> for One {
    type Output = End;
    fn sub(self, _: Bit) -> End {
        End
    }
}
// Decrementing an even value requires proving the inner operator and
// then checking a bound on its result.
impl<A: Unsigned> Sub<Bit> for N<A, Zero>
where
    A: Sub<Bit>,
    Dec<A>: Unsigned,
{
    type Output = N<Dec<A>, Bit>;
    fn sub(self, _: Bit) -> Self::Output {
        loop {}
    }
}
impl<A, B> Shl<End> for N<A, B> {
    type Output = Self;
    fn shl(self, _: End) -> Self {
        self
    }
}
impl<A, B, C, D> Shl<N<C, D>> for N<A, B>
where
    N<C, D>: Sub<Bit>,
    N<N<A, B>, Zero>: Shl<Dec<N<C, D>>>,
{
    type Output = Left<N<N<A, B>, Zero>, Dec<N<C, D>>>;
    fn shl(self, _: N<C, D>) -> Self::Output {
        loop {}
    }
}
type Ten = Left<Five, One>;
fn main() {
    type Four = N<N<One, Zero>, Zero>;
    println!("{}", <Dec<Four> as Unsigned>::VALUE);
    println!("{}", <Dec<One> as Unsigned>::VALUE);
    println!("{}", <Left<Five, One> as Unsigned>::VALUE);
    println!("{}", <Left<Five, One> as Unsigned>::value());
    println!("{}", Ten::value());
    println!("{}", <<Five as Shl<One>>::Output as Unsigned>::VALUE);
    println!("{}", <<One as Sub<One>>::Output as Unsigned>::VALUE);
}
