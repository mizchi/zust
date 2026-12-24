// A trait with only a callable blanket impl (nom's `impl<F: FnMut(I) -> IResult<I, O, E>> Parser<I, O, E> for F`)
// gives its default `into` to callables alone: `|c: &[u8]| c.into()` is `From<&[u8]> for Vec<u8>` (cexpr's `c_string`)
#[derive(Debug)]
pub enum Err<E> { Error(E) }
#[derive(Debug)]
pub struct Er<I>(I);
pub type IResult<I, O, E = Er<I>> = Result<(I, O), Err<E>>;
pub struct Into2<F>(F);
pub trait Parser<I, O, E> {
  fn parse(&mut self, input: I) -> IResult<I, O, E>;
  fn into<O2: From<O>>(self) -> Into2<Self> where Self: Sized { Into2(self) }
}
impl<'a, I, O, E, F> Parser<I, O, E> for F
where
  F: FnMut(I) -> IResult<I, O, E> + 'a,
{
  fn parse(&mut self, i: I) -> IResult<I, O, E> {
    self(i)
  }
}
fn mymap<I, O1, O2, E, F, G>(mut parser: F, mut f: G) -> impl FnMut(I) -> IResult<I, O2, E>
where
  F: Parser<I, O1, E>,
  G: FnMut(O1) -> O2,
{
  move |input: I| {
    let (input, o1) = parser.parse(input)?;
    Ok((input, f(o1)))
  }
}

pub fn myis_not2<T, Input: Clone, Error>(arr: T) -> impl Fn(Input) -> IResult<Input, Input, Error>
{
  move |i: Input| {
    let _ = &arr;
    Ok((i.clone(), i))
  }
}

fn c_string(i: &[u8]) -> IResult<&[u8], Vec<u8>> {
    mymap(myis_not2(5u8), |c: &[u8]| c.into())(i)
}

fn main() {
    println!("{:?}", c_string(b"ab"));
}
