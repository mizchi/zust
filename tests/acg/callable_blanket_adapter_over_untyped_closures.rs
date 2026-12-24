// An adapter's call over an `alt((map(..), ..))` whose closures nothing types: the parsers' I is the input's,
// through the trait's one callable blanket impl, as rustc infers it (nom's escaped char in cexpr's `literal.rs`)
type IResult<I, O, E> = Result<(I, O), E>;

trait Parser<I, O, E> {
    fn parse(&mut self, input: I) -> IResult<I, O, E>;
}

impl<I, O, E, F> Parser<I, O, E> for F
where
    F: FnMut(I) -> IResult<I, O, E>,
{
    fn parse(&mut self, i: I) -> IResult<I, O, E> {
        self(i)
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

fn preceded<I, O1, O2, E, F: Parser<I, O1, E>, G: Parser<I, O2, E>>(mut first: F, mut second: G) -> impl FnMut(I) -> IResult<I, O2, E> {
    move |input: I| {
        let (input, _) = first.parse(input)?;
        second.parse(input)
    }
}

fn byte(c: u8) -> impl Fn(&[u8]) -> IResult<&[u8], u8, ()> {
    move |i: &[u8]| match i.split_first() {
        Some((&b, rest)) if b == c => Ok((rest, b)),
        _ => Err(()),
    }
}

fn one_of(set: &'static [u8]) -> impl Fn(&[u8]) -> IResult<&[u8], u8, ()> {
    move |i: &[u8]| match i.split_first() {
        Some((&b, rest)) if set.contains(&b) => Ok((rest, b)),
        _ => Err(()),
    }
}

fn escaped_char(i: &[u8]) -> IResult<&[u8], Vec<u8>, ()> {
    preceded(
        byte(b'\\'),
        alt((
            map(one_of(b"nt\\"), |c| match c {
                b'n' => vec![b'\n'],
                b't' => vec![b'\t'],
                c => vec![c],
            }),
            map(byte(b'x'), |x| vec![x, x]),
        )),
    )(i)
}

fn main() {
    for s in [&br"\n."[..], br"\t", br"\\", br"\x", br"\q", b"n"] {
        println!("{:?}", escaped_char(s));
    }
}
