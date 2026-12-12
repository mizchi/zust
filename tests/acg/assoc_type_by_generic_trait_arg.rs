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

trait Input {}
impl Input for [u8; 5] {}
struct Context<C>(C);

trait Make<I: Input> {
    fn from_input(input: &I) -> Self;
    fn input_size() -> usize;
}

impl<I: Input, C: Default> Make<I> for Context<C> {
    fn from_input(_: &I) -> Self { Context(C::default()) }
    fn input_size() -> usize { core::mem::size_of::<I>() }
}

fn convert<I: Input, Error: Make<I>>(input: &mut I) -> Error {
    Make::from_input(input)
}

fn main() {
    let n: u8 = and(W(1u8), W(2u16));
    println!("{}", n);
    let mut input = [0u8; 5];
    let inferred = convert::<_, Context<u16>>(&mut input);
    let explicit = <Context<u16> as Make<[u8; 5]>>::from_input(&input);
    let size = <Context<u16> as Make<[u8; 5]>>::input_size();
    println!("{} {} {size}", inferred.0, explicit.0);
}
