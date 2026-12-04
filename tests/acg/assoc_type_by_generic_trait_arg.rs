trait PA<Rhs> {
    type Output;
    fn pa(self, rhs: Rhs) -> Self::Output;
}
struct A;
struct W<X>(X);
impl PA<A> for W<u8> {
    type Output = A;
    fn pa(self, _: A) -> A { A }
}
impl<Y> PA<W<Y>> for W<u8> {
    type Output = u8;
    fn pa(self, _: W<Y>) -> u8 { 7 }
}
fn and<R>(x: W<u8>, rhs: R) -> <W<u8> as PA<R>>::Output
where
    W<u8>: PA<R>,
{
    x.pa(rhs)
}
fn main() {
    let n: u8 = and(W(1u8), W(2u16));
    println!("{}", n);
}
