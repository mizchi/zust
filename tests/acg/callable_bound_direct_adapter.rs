use std::marker::PhantomData;
trait Parser<I, O, E>: Sized {
    fn parse_next(&mut self, input: &mut I) -> Result<O, E>;
    fn void(self) -> Void<Self, I, O, E> {
        Void {
            parser: self,
            marker: PhantomData,
        }
    }
}
impl<I, O, E, F: FnMut(&mut I) -> Result<O, E>> Parser<I, O, E> for F {
    fn parse_next(&mut self, input: &mut I) -> Result<O, E> {
        self(input)
    }
}
struct Void<F, I, O, E> {
    parser: F,
    marker: PhantomData<(I, O, E)>,
}
impl<I, O, E, F: Parser<I, O, E>> Parser<I, (), E> for Void<F, I, O, E> {
    fn parse_next(&mut self, input: &mut I) -> Result<(), E> {
        self.parser.parse_next(input).map(|_| ())
    }
}
trait Stream {
    type Slice;
    fn empty() -> Self::Slice;
}
impl Stream for &[u8] {
    type Slice = Self;
    fn empty() -> Self::Slice {
        b""
    }
}
impl<I: Stream, E> Parser<I, Self, E> for u8 {
    fn parse_next(&mut self, _: &mut I) -> Result<Self, E> {
        Ok(*self)
    }
}
fn eof<I: Stream, E>(_: &mut I) -> Result<I::Slice, E> {
    Ok(I::empty())
}
fn structure<'i, E>(input: &mut &'i [u8], mut end: E) -> Result<(), ()>
where
    E: Parser<&'i [u8], (), ()>,
{
    end.parse_next(input)
}
fn body(mut input: &[u8]) -> Result<(), ()> {
    structure(&mut input, eof.void())
}

trait Output: Sized {
    fn structure<'i, E>(first: Self, input: &mut &'i [u8], end: E) -> Result<Self, ()>
    where
        E: Parser<&'i [u8], (), ()>;
}
impl Output for u32 {
    fn structure<'i, E>(first: Self, input: &mut &'i [u8], mut end: E) -> Result<Self, ()>
    where
        E: Parser<&'i [u8], (), ()>,
    {
        end.parse_next(input)?;
        Ok(first)
    }
}
fn signature<T: Output>(first: T, input: &mut &[u8]) -> Result<T, ()> {
    T::structure(first, input, eof.void())
}
fn finish<T: Output>(first: T, input: &mut &[u8]) -> Result<T, ()> {
    T::structure(first, input, b')'.void())
}
fn main() {
    println!("{:?}", finish(19u32, &mut &b")"[..]));
    println!("{:?}", body(b""));
    println!(
        "{:?} {:?}",
        signature(42u32, &mut &b""[..]),
        signature(37u32, &mut &b"a"[..])
    );
}
