// The separator is inferred from the impl for a byte. Self in a bound
// on the input type denotes the separator, including in nested arguments.
trait Parser<I, O, E> {
    fn parse_next(&mut self, i: &mut I) -> Result<O, E>;
}
impl<I, O, E, F: FnMut(&mut I) -> Result<O, E>> Parser<I, O, E> for F {
    fn parse_next(&mut self, i: &mut I) -> Result<O, E> {
        self(i)
    }
}
trait Stream {}
impl Stream for &[u8] {}
trait Compare<T> {}
impl Compare<u8> for &[u8] {}
impl Compare<Option<u8>> for &[u8] {}
trait Error<I> {}
impl<I> Error<I> for () {}
impl<I, E> Parser<I, Self, E> for u8
where
    I: Stream + Compare<Self> + Compare<Option<Self>>,
    E: Error<I>,
{
    fn parse_next(&mut self, _: &mut I) -> Result<Self, E> {
        Ok(*self)
    }
}
fn element(_: &mut &[u8]) -> Result<(), ()> {
    Ok(())
}
fn separated<I, O, Sep, E, F, S>(mut f: F, mut p: S) -> impl Parser<I, O, E>
where
    F: Parser<I, O, E>,
    S: Parser<I, Sep, E>,
{
    move |i: &mut I| {
        let _ = p.parse_next(i)?;
        f.parse_next(i)
    }
}
fn main() {
    let mut out = separated(element, b'.');
    let mut bytes: &[u8] = b"abc";
    let x: Result<(), ()> = out.parse_next(&mut bytes);
    println!("{x:?}");
}
