// A constant of a generic type through an alias of an instance, `Pt::GENERATOR` of `type Pt = Point<P256>;`, as the
// left side of an operator: the inference knows its type (p256).
use std::borrow::Borrow;
use std::ops::Mul;
trait Curve: Copy {
    type Scalar: Copy;
}
trait Double {
    fn double(&self) -> Self;
}
type Scalar<C> = <C as Curve>::Scalar;
#[derive(Clone, Copy, Debug, PartialEq)]
struct S(u32);
#[derive(Clone, Copy, Debug, PartialEq)]
struct P256;
impl Curve for P256 {
    type Scalar = S;
}
#[derive(Clone, Copy, Debug, PartialEq)]
struct Point<C: Curve>(u32, std::marker::PhantomData<C>);
impl<C: Curve<Scalar = S>> Double for Point<C> {
    fn double(&self) -> Self {
        Point(self.0 * 2, self.1)
    }
}
impl<C: Curve<Scalar = S>> Point<C> {
    const GENERATOR: Self = Point(7, std::marker::PhantomData);
    fn mul(&self, k: &Scalar<C>) -> Self {
        Point(self.0 * k.0, self.1)
    }
}
impl<C, K> Mul<K> for Point<C>
where
    Self: Double,
    C: Curve<Scalar = S>,
    K: Borrow<Scalar<C>>,
{
    type Output = Self;
    fn mul(self, k: K) -> Self {
        Point::mul(&self, k.borrow())
    }
}
impl<C, K> Mul<K> for &Point<C>
where
    Self: Double,
    C: Curve<Scalar = S>,
    K: Borrow<Scalar<C>>,
{
    type Output = Point<C>;
    fn mul(self, k: K) -> Point<C> {
        Point::mul(self, k.borrow())
    }
}
impl<C> Mul<&Scalar<C>> for &Point<C>
where
    Point<C>: Double,
    C: Curve<Scalar = S>,
{
    type Output = Point<C>;
    fn mul(self, k: &Scalar<C>) -> Point<C> {
        Point::mul(self, k)
    }
}
type Pt = Point<P256>;
fn main() {
    let k = S(3);
    let p: Pt = Point(5, std::marker::PhantomData);
    println!("{} {} {}", (p * k).0, (p * &k).0, (&p * &k).0);
    println!("{} {}", (Pt::GENERATOR * k).0, Pt::GENERATOR.double().0);
}
