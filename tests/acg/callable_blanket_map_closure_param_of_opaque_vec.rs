// `map(wrapv(p), |v| v.len())` through a callable blanket impl: the closure's parameter is the `Vec<O>` the inner
// `impl FnMut` returns, a closure's type with its captures (nom's `map(many0(..), |v| ..)`)
type IResult<I, O, E> = Result<(I, O), E>;
trait Parser<I, O, E> {
    fn parse(&mut self, input: I) -> IResult<I, O, E>;
}
impl<I, O, E, F> Parser<I, O, E> for F where F: FnMut(I) -> IResult<I, O, E> {
    fn parse(&mut self, i: I) -> IResult<I, O, E> { self(i) }
}
fn wrapv<I, O, E, F: Parser<I, O, E>>(mut f: F) -> impl FnMut(I) -> IResult<I, Vec<O>, E> {
    move |i: I| f.parse(i).map(|(i, o)| (i, vec![o]))
}
fn map<I, O1, O2, E, F: Parser<I, O1, E>, G: FnMut(O1) -> O2>(mut parser: F, mut f: G) -> impl FnMut(I) -> IResult<I, O2, E> {
    move |input: I| {
        let (input, o1) = parser.parse(input)?;
        Ok((input, f(o1)))
    }
}
fn digit(input: &[u8]) -> IResult<&[u8], u8, ()> {
    match input.split_first() { Some((&b, rest)) => Ok((rest, b)), None => Err(()) }
}
fn main() {
    let mut m = map(wrapv(digit), |v| v.len());
    println!("{:?}", m(&b"12"[..]));
    let mut n = map(wrapv(|i| digit(i)), |v| v.len() + 1);
    println!("{:?}", n(&b"12"[..]));
}
