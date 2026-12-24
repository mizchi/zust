// nom-like `alt((delimited(..), map(..)))` over `&[u8]`: the tuple's `Alt` impl asks `I: Clone`, which std's
// `impl Clone for &T` gives a shared reference of any lifetime (cexpr's `delimited(p("("), .., p(")"))` in an `alt`)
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

fn delimited<I, O1, O2, O3, E, F, G, H>(mut first: F, mut second: G, mut third: H) -> impl FnMut(I) -> IResult<I, O2, E>
where
    F: Parser<I, O1, E>,
    G: Parser<I, O2, E>,
    H: Parser<I, O3, E>,
{
    move |input: I| {
        let (input, _) = first.parse(input)?;
        let (input, o2) = second.parse(input)?;
        third.parse(input).map(|(i, _)| (i, o2))
    }
}

fn p(c: u8) -> impl Fn(&[u8]) -> IResult<&[u8], u8, u8> {
    move |input: &[u8]| match input.split_first() {
        Some((&b, rest)) if b == c => Ok((rest, b)),
        _ => Err(c),
    }
}


trait Alt<I, O, E> {
    fn choice(&mut self, input: I) -> IResult<I, O, E>;
}

impl<I: Clone, O, E, A: Parser<I, O, E>, B: Parser<I, O, E>> Alt<I, O, E> for (A, B) {
    fn choice(&mut self, input: I) -> IResult<I, O, E> {
        match self.0.parse(input.clone()) {
            Err(_) => self.1.parse(input),
            res => res,
        }
    }
}

fn alt<I: Clone, O, E, List: Alt<I, O, E>>(mut l: List) -> impl FnMut(I) -> IResult<I, O, E> {
    move |i: I| l.choice(i)
}

fn map<I, O1, O2, E, F: Parser<I, O1, E>, G: FnMut(O1) -> O2>(mut parser: F, mut f: G) -> impl FnMut(I) -> IResult<I, O2, E> {
    move |input: I| {
        let (input, o1) = parser.parse(input)?;
        Ok((input, f(o1)))
    }
}

#[derive(Copy, Clone)]
struct PRef<'a>(&'a u8);

impl<'a> PRef<'a> {
    fn digit(self, input: &'_ [u8]) -> IResult<&'_ [u8], i64, u8> {
        match input.split_first() {
            Some((&b, rest)) if b.is_ascii_digit() => Ok((rest, (b - b'0') as i64 + *self.0 as i64)),
            _ => Err(0),
        }
    }
    fn paren(self, input: &'_ [u8]) -> IResult<&'_ [u8], i64, u8> {
        delimited(p(b'('), |i| self.digit(i), p(b')'))(input)
    }
    fn atom(self, input: &'_ [u8]) -> IResult<&'_ [u8], i64, u8> {
        alt((delimited(p(b'('), |i| self.atom(i), p(b')')), map(p(b'5'), |d| d as i64 * 10)))(input)
    }
}

fn main() {
    let base = 1u8;
    let r = PRef(&base);
    println!("{:?}", r.paren(b"(4)x"));
    println!("{:?}", r.paren(b"(4"));
    println!("{:?}", r.paren(b"4)"));
    println!("{:?} {:?} {:?}", r.atom(b"((5))"), r.atom(b"5"), r.atom(b"(x"));
}
