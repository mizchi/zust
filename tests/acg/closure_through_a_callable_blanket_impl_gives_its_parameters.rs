// A closure through a blanket impl of a trait over callables (`impl<I, O, E, F: FnMut(I) -> IResult<I, O, E>> Parser<I,
// O, E> for F`): the impl's parameters come from the closure's signature, a borrowed input `&[u8]` too (cexpr's
// `numeric(|i| self.literal(i))` through nom's `map_opt`), and an input the trait names beside the output.
type IResult<I, O, E> = Result<(I, O), E>;

trait Parser<I, O, E> {
    fn parse(&mut self, input: I) -> IResult<I, O, E>;
}

impl<'a, I, O, E, F> Parser<I, O, E> for F
where
    F: FnMut(I) -> IResult<I, O, E> + 'a,
{
    fn parse(&mut self, i: I) -> IResult<I, O, E> {
        self(i)
    }
}

fn map_opt<I: Clone, O1, O2, E, F, G>(mut parser: F, mut f: G) -> impl FnMut(I) -> IResult<I, O2, E>
where
    F: Parser<I, O1, E>,
    G: FnMut(O1) -> Option<O2>,
    E: From<u8>,
{
    move |input: I| {
        let (rest, o1) = parser.parse(input)?;
        match f(o1) {
            Some(o2) => Ok((rest, o2)),
            None => Err(E::from(0)),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
enum EvalResult {
    Int(i64),
    Str(u8),
}

impl EvalResult {
    fn as_numeric(self) -> Option<EvalResult> {
        match self {
            EvalResult::Int(_) => Some(self),
            _ => None,
        }
    }
}

fn numeric<I: Clone, E: From<u8>, F>(f: F) -> impl FnMut(I) -> IResult<I, EvalResult, E>
where
    F: FnMut(I) -> IResult<I, EvalResult, E>,
{
    map_opt(f, EvalResult::as_numeric)
}

#[derive(Copy, Clone)]
struct PRef<'a>(&'a u8);

impl<'a> PRef<'a> {
    fn literal(self, input: &'_ [u8]) -> IResult<&'_ [u8], EvalResult, u8> {
        match input.split_first() {
            Some((&b, rest)) if b.is_ascii_digit() => Ok((rest, EvalResult::Int((b - b'0') as i64 + *self.0 as i64))),
            Some((&b, rest)) => Ok((rest, EvalResult::Str(b))),
            None => Err(9),
        }
    }
    fn unary(self, input: &'_ [u8]) -> IResult<&'_ [u8], EvalResult, u8> {
        numeric(|i| self.literal(i))(input)
    }
}

fn half(x: u32) -> Option<u32> {
    if x % 2 == 0 { Some(x / 2) } else { None }
}

trait Source<I, O> {
    fn get(&mut self, i: I) -> O;
}
impl<I, O, F: FnMut(I) -> O> Source<I, O> for F {
    fn get(&mut self, i: I) -> O {
        self(i)
    }
}

fn pipe<I, O1, O2, F, G>(mut src: F, mut g: G) -> impl FnMut(I) -> Option<O2>
where
    F: Source<I, O1>,
    G: FnMut(O1) -> Option<O2>,
{
    move |i: I| g(src.get(i))
}

fn wrap<I, F: FnMut(I) -> u32>(f: F) -> impl FnMut(I) -> Option<u32> {
    pipe(f, half)
}

fn main() {
    let base = 1u8;
    let p = PRef(&base);
    println!("{:?}", p.unary(b"7x"));
    println!("{:?}", p.unary(b"s"));
    println!("{:?}", p.unary(b""));
    let mut w = wrap(|k: u32| k * 2);
    println!("{:?}", w(3));
    let mut v = wrap(|k| k + 1);
    println!("{:?}", v(3u32));
    let base = 5u32;
    let x = wrap(|k: &u32| *k + base)(&1);
    println!("{:?}", x);
}
