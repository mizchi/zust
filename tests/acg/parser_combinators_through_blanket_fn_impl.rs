pub type IResult<I, O, E = ()> = Result<(I, O), E>;

pub trait Parser<I, O, E> {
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

pub trait Input: Clone {
    fn first_char(&self) -> Option<char>;
    fn advance(&self, n: usize) -> Self;
    fn starts(&self, t: &str) -> bool;
}

impl<'a> Input for &'a str {
    fn first_char(&self) -> Option<char> {
        self.chars().next()
    }
    fn advance(&self, n: usize) -> Self {
        &self[n..]
    }
    fn starts(&self, t: &str) -> bool {
        self.starts_with(t)
    }
}

pub fn char<I: Input, E: Default>(c: char) -> impl Fn(I) -> IResult<I, char, E> {
    move |i: I| match i.first_char() {
        Some(x) if x == c => Ok((i.advance(c.len_utf8()), c)),
        _ => Err(E::default()),
    }
}

pub fn tag<'t, I: Input, E: Default>(t: &'t str) -> impl Fn(I) -> IResult<I, I, E> + 't {
    move |i: I| if i.starts(t) { Ok((i.advance(t.len()), i.clone())) } else { Err(E::default()) }
}

pub fn opt<I: Clone, O, E, F>(mut f: F) -> impl FnMut(I) -> IResult<I, Option<O>, E>
where
    F: Parser<I, O, E>,
{
    move |i: I| match f.parse(i.clone()) {
        Ok((r, o)) => Ok((r, Some(o))),
        Err(_) => Ok((i, None)),
    }
}

pub fn pair<I, O1, O2, E, F, G>(mut f: F, mut g: G) -> impl FnMut(I) -> IResult<I, (O1, O2), E>
where
    F: Parser<I, O1, E>,
    G: Parser<I, O2, E>,
{
    move |i: I| {
        let (i, a) = f.parse(i)?;
        let (i, b) = g.parse(i)?;
        Ok((i, (a, b)))
    }
}

pub fn delimited<I, O1, O2, O3, E, F, G, H>(mut f: F, mut g: G, mut h: H) -> impl FnMut(I) -> IResult<I, O2, E>
where
    F: Parser<I, O1, E>,
    G: Parser<I, O2, E>,
    H: Parser<I, O3, E>,
{
    move |i: I| {
        let (i, _) = f.parse(i)?;
        let (i, o) = g.parse(i)?;
        let (i, _) = h.parse(i)?;
        Ok((i, o))
    }
}

fn digit(i: &str) -> IResult<&str, u32> {
    match i.chars().next().and_then(|c| c.to_digit(10)) {
        Some(d) => Ok((&i[1..], d)),
        None => Err(()),
    }
}

fn signed(i: &str) -> IResult<&str, i64> {
    let (i, (s, d)) = pair(opt(char('-')), digit)(i)?;
    Ok((i, if s.is_some() { -(d as i64) } else { d as i64 }))
}

fn paren(i: &str) -> IResult<&str, i64> {
    delimited(char('('), signed, char(')'))(i)
}

fn kw(i: &str) -> IResult<&str, &str> {
    delimited(tag("<"), tag("fn"), tag(">"))(i)
}

// (a fn item for a `F: Parser<I, O, E>` whose result the combinator's closure returns: what `f.parse(i)` gives
// borrows no part of `f`)
pub fn twice<I, O, E, F>(mut f: F) -> impl FnMut(I) -> IResult<I, (O, O), E>
where
    F: Parser<I, O, E>,
{
    move |i: I| {
        let (i, a) = f.parse(i)?;
        let (i, b) = f.parse(i)?;
        Ok((i, (a, b)))
    }
}

fn maybe_digit(i: &str) -> IResult<&str, Option<u32>> {
    opt(digit)(i)
}

fn two_digits(i: &str) -> IResult<&str, (u32, u32)> {
    twice(digit)(i)
}

fn sign_and_digit(i: &str) -> IResult<&str, (Option<char>, char)> {
    pair(opt(char('-')), char('3'))(i)
}

fn main() {
    println!("{:?} {:?}", signed("-7x"), signed("3"));
    println!("{:?} {:?}", paren("(-4)!"), paren("4"));
    println!("{:?}", kw("<fn>z"));
    println!("{:?} {:?} {:?}", maybe_digit("4x"), maybe_digit("x"), two_digits("12z"));
    println!("{:?} {:?}", sign_and_digit("-3"), sign_and_digit("3!"));
}
