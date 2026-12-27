// The error of the opaque parser is fixed by the enclosing question mark.
use std::marker::PhantomData;
trait Parser<I, O, E> {
    fn parse_next(&mut self, input: &mut I) -> Result<O, E>;
    fn void(self) -> Void<Self, I, O, E>
    where
        Self: Sized,
    {
        Void(self, PhantomData)
    }
}
struct Void<P, I, O, E>(P, PhantomData<(I, O, E)>);
impl<I, O, E, P: Parser<I, O, E>> Parser<I, (), E> for Void<P, I, O, E> {
    fn parse_next(&mut self, input: &mut I) -> Result<(), E> {
        self.0.parse_next(input).map(|_| ())
    }
}
impl<I, O, E, F: FnMut(&mut I) -> Result<O, E>> Parser<I, O, E> for F {
    fn parse_next(&mut self, input: &mut I) -> Result<O, E> {
        self(input)
    }
}
impl<I, A, B, E, P: Parser<I, A, E>, Q: Parser<I, B, E>> Parser<I, (A, B), E> for (P, Q) {
    fn parse_next(&mut self, input: &mut I) -> Result<(A, B), E> {
        Ok((self.0.parse_next(input)?, self.1.parse_next(input)?))
    }
}
fn take_until<I, E>(n: u8) -> impl Parser<I, u8, E> {
    move |_: &mut I| Ok(n)
}
fn any<I: Copy, E>(i: &mut I) -> Result<I, E> {
    Ok(*i)
}
fn body(input: &mut u32) -> Result<(), bool> {
    (take_until(0), any).void().parse_next(input)?;
    Ok(())
}
fn main() {
    println!("{:?}", body(&mut 17));
}
