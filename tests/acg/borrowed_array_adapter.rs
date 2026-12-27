trait Parser<I, O, E> {
    fn parse_next(&mut self, i: &mut I) -> Result<O, E>;
    fn map<F: FnMut(O) -> Q, Q>(self, f: F) -> Map<Self, F, I, O, Q, E>
    where
        Self: Sized,
    {
        Map {
            parser: self,
            fun: f,
            phantom: std::marker::PhantomData,
        }
    }
}
struct Map<P, F, I, O, Q, E> {
    parser: P,
    fun: F,
    phantom: std::marker::PhantomData<(I, O, Q, E)>,
}
impl<I, O, Q, E, P: Parser<I, O, E>, F: FnMut(O) -> Q> Parser<I, Q, E> for Map<P, F, I, O, Q, E> {
    fn parse_next(&mut self, i: &mut I) -> Result<Q, E> {
        Ok((self.fun)(self.parser.parse_next(i)?))
    }
}
impl<I, O, E, F: FnMut(&mut I) -> Result<O, E>> Parser<I, O, E> for F {
    fn parse_next(&mut self, i: &mut I) -> Result<O, E> {
        self(i)
    }
}
trait Stream {
    type Slice;
}
impl<'a> Stream for &'a [u8] {
    type Slice = &'a [u8];
}
trait Compare<T> {}
impl<const N: usize> Compare<&[u8; N]> for &[u8] {}
trait Error<I> {}
impl<I> Error<I> for () {}
impl<I: Stream + Compare<Self>, E: Error<I>, const N: usize> Parser<I, Self, E> for &[u8; N] {
    fn parse_next(&mut self, _: &mut I) -> Result<Self, E> {
        Ok(*self)
    }
}
fn element(_: &mut &[u8]) -> Result<(), ()> {
    Ok(())
}
trait Alt<I, O, E> {
    fn choice(&mut self, i: &mut I) -> Result<O, E>;
}
impl<I, O, E, P: Parser<I, O, E>, Q: Parser<I, O, E>> Alt<I, O, E> for (P, Q) {
    fn choice(&mut self, i: &mut I) -> Result<O, E> {
        self.0.parse_next(i)
    }
}
fn alt<I, O, E, T: Alt<I, O, E>>(mut t: T) -> impl Parser<I, O, E> {
    move |i: &mut I| t.choice(i)
}
fn main() {
    let mut bytes: &[u8] = b"abc";
    let other = b"abc".map(|v| {
        println!("{}", v[1]);
    });
    let mut out = alt((other, element));
    let x: Result<(), ()> = out.parse_next(&mut bytes);
    println!("{x:?}");
    let values = [1u8, 2, 3].map(|n| n + 1);
    println!("{values:?}");
}
