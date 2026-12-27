use std::marker::PhantomData;
trait Stream {
    type Slice;
    fn take(&mut self) -> Self::Slice;
}
impl Stream for u32 {
    type Slice = u32;
    fn take(&mut self) -> u32 {
        *self += 1;
        *self
    }
}
trait Parser<I, O, E> {
    fn parse_next(&mut self, i: &mut I) -> Result<O, E>;
    fn value<A>(self, v: A) -> Value<Self, I, O, E, A>
    where
        Self: Sized,
    {
        Value(self, v, PhantomData)
    }
}
struct Value<P, I, O, E, A>(P, A, PhantomData<(I, O, E)>);
impl<P: Parser<I, O, E>, I, O, E, A> Value<P, I, O, E, A> {
    fn read(mut self, i: &mut I) -> Result<A, E> {
        self.0.parse_next(i)?;
        Ok(self.1)
    }
}
impl<I, O, E, F: FnMut(&mut I) -> Result<O, E>> Parser<I, O, E> for F {
    fn parse_next(&mut self, i: &mut I) -> Result<O, E> {
        self(i)
    }
}
impl<I: Stream, E> Parser<I, I::Slice, E> for &str {
    fn parse_next(&mut self, i: &mut I) -> Result<I::Slice, E> {
        Ok(i.take())
    }
}
fn run(i: &mut u32) -> Result<bool, bool> {
    "literal".value(true).read(i)
}
fn main() {
    let mut n = 8;
    println!("{:?} {}", run(&mut n), n);
}
