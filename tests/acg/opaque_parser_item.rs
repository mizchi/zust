use std::borrow::Borrow;
use std::marker::PhantomData;

trait Parser<I, O, E> {
    fn verify<F, T>(self, f: F) -> Verify<Self, F, I, O, T, E>
    where
        Self: Sized,
        F: FnMut(&T) -> bool,
        O: Borrow<T>,
    {
        Verify(self, f, PhantomData)
    }

    fn parse_next(&mut self, input: &mut I) -> Result<O, E>;
}

impl<I, O, E, F: FnMut(&mut I) -> Result<O, E>> Parser<I, O, E> for F {
    fn parse_next(&mut self, input: &mut I) -> Result<O, E> { self(input) }
}

struct Verify<P, F, I, O, T, E>(P, F, PhantomData<(I, O, T, E)>);

impl<P, F, I, O, T, E> Parser<I, O, E> for Verify<P, F, I, O, T, E>
where
    P: Parser<I, O, E>,
    F: FnMut(&T) -> bool,
    O: Borrow<T>,
{
    fn parse_next(&mut self, input: &mut I) -> Result<O, E> {
        let token = self.0.parse_next(input)?;
        assert!((self.1)(token.borrow()));
        Ok(token)
    }
}

trait Stream {
    type Token;
    fn read(&mut self) -> Self::Token;
}

impl Stream for u32 {
    type Token = u8;
    fn read(&mut self) -> u8 { *self as u8 }
}

impl Stream for u16 {
    type Token = u8;
    fn read(&mut self) -> u8 { (*self + 1) as u8 }
}

fn any<I: Stream, E>(input: &mut I) -> Result<I::Token, E> { Ok(input.read()) }

fn traced<I: Stream, O, E>(_label: &str, parser: impl Parser<I, O, E>) -> impl Parser<I, O, E> {
    parser
}

fn token<I: Stream, E>() -> impl Parser<I, I::Token, E> {
    traced("token", any)
}

fn direct<I: Stream, E>() -> impl Parser<I, I::Token, E> { any }

fn checked<I: Stream<Token = u8>, E>(min: u8) -> impl Parser<I, I::Token, E> {
    traced("checked", any.verify(move |t: &I::Token| *t >= min))
}

fn main() {
    let a: Result<u8, u16> = token().parse_next(&mut 41u32);
    let b: Result<u8, u32> = token().parse_next(&mut 41u16);
    let c: Result<u8, ()> = direct().parse_next(&mut 9u16);
    let d: Result<u8, ()> = checked(9).parse_next(&mut 8u16);
    println!("{a:?} {b:?} {c:?} {d:?}");
}
