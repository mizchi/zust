// A five-element `alt((..))` of nom-like parsers whose first element is a closure: the closures' bounds through the
// callable blanket impl at the I, O and E the other elements give (cexpr's `expr` in `expr.rs`)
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

impl<I: Clone, O, E, A: Parser<I, O, E>, B: Parser<I, O, E>, C: Parser<I, O, E>, D: Parser<I, O, E>, F: Parser<I, O, E>>
    Alt<I, O, E> for (A, B, C, D, F)
{
    fn choice(&mut self, input: I) -> IResult<I, O, E> {
        if let Ok(r) = self.0.parse(input.clone()) {
            return Ok(r);
        }
        if let Ok(r) = self.1.parse(input.clone()) {
            return Ok(r);
        }
        if let Ok(r) = self.2.parse(input.clone()) {
            return Ok(r);
        }
        if let Ok(r) = self.3.parse(input.clone()) {
            return Ok(r);
        }
        self.4.parse(input)
    }
}

fn alt<I: Clone, O, E, List: Alt<I, O, E>>(mut l: List) -> impl FnMut(I) -> IResult<I, O, E> {
    move |i: I| l.choice(i)
}

fn tag(t: &'static [u8]) -> impl Fn(&[u8]) -> IResult<&[u8], &[u8], u8> {
    move |input: &[u8]| {
        if input.starts_with(t) { Ok((&input[t.len()..], &input[..t.len()])) } else { Err(t[0]) }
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

fn map<I, O1, O2, E, F: Parser<I, O1, E>, G: FnMut(O1) -> O2>(mut parser: F, mut f: G) -> impl FnMut(I) -> IResult<I, O2, E> {
    move |input: I| {
        let (input, o1) = parser.parse(input)?;
        Ok((input, f(o1)))
    }
}

#[derive(Debug, PartialEq)]
enum Val {
    Int(i64),
    Str(Vec<u8>),
}

struct Ctx {
    base: i64,
}

#[derive(Copy, Clone)]
struct PRef<'a>(&'a Ctx);

impl<'a> PRef<'a> {
    fn number<'i>(self, input: &'i [u8]) -> IResult<&'i [u8], Val, u8> {
        match input.split_first() {
            Some((&b, rest)) if b.is_ascii_digit() => Ok((rest, Val::Int((b - b'0') as i64 + self.0.base))),
            _ => Err(1),
        }
    }
    fn word<'i>(self, input: &'i [u8]) -> IResult<&'i [u8], Val, u8> {
        let n = input.iter().take_while(|b| b.is_ascii_alphabetic()).count();
        if n == 0 { Err(2) } else { Ok((&input[n..], Val::Str(input[..n].to_vec()))) }
    }
    fn quoted<'i>(self, input: &'i [u8]) -> IResult<&'i [u8], Val, u8> {
        let (rest, _) = tag(b"'")(input)?;
        let (rest, v) = self.word(rest)?;
        let (rest, _) = tag(b"'")(rest)?;
        Ok((rest, v))
    }
    fn value<'i>(self, input: &'i [u8]) -> IResult<&'i [u8], Val, u8> {
        alt((
            |i| self.number(i),
            delimited(tag(b"("), |i| self.value(i), tag(b")")),
            |i| self.quoted(i),
            map(tag(b"nil"), |_| Val::Str(vec![])),
            |i| self.word(i),
        ))(input)
    }
}

fn main() {
    let ctx = Ctx { base: 40 };
    let c = PRef(&ctx);
    for s in [&b"1x"[..], b"((2))", b"'ab'!", b"nil", b"zz9", b"?"] {
        println!("{:?}", c.value(s));
    }
}
