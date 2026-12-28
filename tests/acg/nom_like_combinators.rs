// nom 8's combinators: fns that return `impl Parser<I, Output = O, Error = E>` over fn items, closures, `impl FnMut`
// results and each other, whose type arguments only the bindings of the `Parser` bounds give (av1-grain, exr)
#[derive(Debug, Clone, PartialEq)]
pub enum NErr<E> {
    Error(E),
    Failure(E),
}
pub type IResult<I, O, E = Er<I>> = Result<(I, O), NErr<E>>;
#[derive(Debug, Clone, PartialEq)]
pub struct Er<I> {
    input: I,
    code: u8,
}
pub trait ParseError<I>: Sized {
    fn from_kind(input: I, code: u8) -> Self;
}
impl<I> ParseError<I> for Er<I> {
    fn from_kind(input: I, code: u8) -> Self {
        Er { input, code }
    }
}
pub trait FromExternalError<I, E> {
    fn from_external_error(input: I, code: u8, e: E) -> Self;
}
impl<I, E> FromExternalError<I, E> for Er<I> {
    fn from_external_error(input: I, code: u8, _: E) -> Self {
        Er { input, code }
    }
}
pub trait Input: Clone + Sized {
    type Item;
    fn len(&self) -> usize;
    fn split(&self, n: usize) -> (Self, Self);
    fn at(&self, n: usize) -> Option<Self::Item>;
}
impl<'a> Input for &'a str {
    type Item = char;
    fn len(&self) -> usize {
        str::len(self)
    }
    fn split(&self, n: usize) -> (Self, Self) {
        (&self[n..], &self[..n])
    }
    fn at(&self, n: usize) -> Option<char> {
        self[n..].chars().next()
    }
}
pub trait Compare<T> {
    fn starts(&self, t: T) -> bool;
}
impl<'a, 'b> Compare<&'b str> for &'a str {
    fn starts(&self, t: &'b str) -> bool {
        self.starts_with(t)
    }
}
pub trait AsChar {
    fn ch(self) -> char;
}
impl AsChar for char {
    fn ch(self) -> char {
        self
    }
}
pub trait Parser<Inp> {
    type Output;
    type Error: ParseError<Inp>;
    fn parse(&mut self, input: Inp) -> IResult<Inp, Self::Output, Self::Error>;
}
impl<I, O, E: ParseError<I>, F> Parser<I> for F
where
    F: FnMut(I) -> IResult<I, O, E>,
{
    type Output = O;
    type Error = E;
    fn parse(&mut self, i: I) -> IResult<I, O, E> {
        self(i)
    }
}
pub struct Preceded<F, G> {
    f: F,
    g: G,
}
impl<I, E: ParseError<I>, F: Parser<I, Error = E>, G: Parser<I, Error = E>> Parser<I> for Preceded<F, G> {
    type Output = <G as Parser<I>>::Output;
    type Error = E;
    fn parse(&mut self, i: I) -> IResult<I, Self::Output, E> {
        let (i, _) = self.f.parse(i)?;
        self.g.parse(i)
    }
}
pub struct Terminated<F, G> {
    f: F,
    g: G,
}
impl<I, E: ParseError<I>, F: Parser<I, Error = E>, G: Parser<I, Error = E>> Parser<I> for Terminated<F, G> {
    type Output = <F as Parser<I>>::Output;
    type Error = E;
    fn parse(&mut self, i: I) -> IResult<I, Self::Output, E> {
        let (i, o) = self.f.parse(i)?;
        let (i, _) = self.g.parse(i)?;
        Ok((i, o))
    }
}
pub fn preceded<I, O, E: ParseError<I>, F, G>(first: F, second: G) -> impl Parser<I, Output = O, Error = E>
where
    F: Parser<I, Error = E>,
    G: Parser<I, Output = O, Error = E>,
{
    Preceded { f: first, g: second }
}
pub fn terminated<I, O, E: ParseError<I>, F, G>(first: F, second: G) -> impl Parser<I, Output = O, Error = E>
where
    F: Parser<I, Output = O, Error = E>,
    G: Parser<I, Error = E>,
{
    Terminated { f: first, g: second }
}
pub fn delimited<I, O, E: ParseError<I>, F, G, H>(
    first: F,
    second: G,
    third: H,
) -> impl Parser<I, Output = O, Error = E>
where
    F: Parser<I, Error = E>,
    G: Parser<I, Output = O, Error = E>,
    H: Parser<I, Error = E>,
{
    preceded(first, terminated(second, third))
}
pub fn tag<T, I, E: ParseError<I>>(t: T) -> impl Fn(I) -> IResult<I, I, E>
where
    I: Input + Compare<T>,
    T: Input,
{
    move |i: I| {
        let n = t.len();
        if i.starts(t.clone()) {
            Ok(i.split(n))
        } else {
            Err(NErr::Error(E::from_kind(i, 1)))
        }
    }
}
pub fn space0<T, E: ParseError<T>>(input: T) -> IResult<T, T, E>
where
    T: Input,
    <T as Input>::Item: AsChar,
{
    let mut n = 0;
    while input.at(n).is_some_and(|c| c.ch() == ' ') {
        n += 1;
    }
    Ok(input.split(n))
}
pub fn line_ending<T, E: ParseError<T>>(input: T) -> IResult<T, T, E>
where
    T: Input + Compare<&'static str>,
{
    if input.starts("\n") {
        Ok(input.split(1))
    } else {
        Err(NErr::Error(E::from_kind(input, 2)))
    }
}
pub struct Ch<E> {
    c: char,
    e: std::marker::PhantomData<E>,
}
impl<'a, E: ParseError<&'a str>> Parser<&'a str> for Ch<E> {
    type Output = char;
    type Error = E;
    fn parse(&mut self, i: &'a str) -> IResult<&'a str, char, E> {
        match i.chars().next() {
            Some(c) if c == self.c => Ok((&i[c.len_utf8()..], c)),
            _ => Err(NErr::Error(E::from_kind(i, 3))),
        }
    }
}
pub fn ch<'a, E: ParseError<&'a str>>(c: char) -> impl FnMut(&'a str) -> IResult<&'a str, char, E> {
    let mut p = Ch {
        c,
        e: std::marker::PhantomData,
    };
    move |i: &'a str| p.parse(i)
}
pub struct Opt<F> {
    p: F,
}
impl<I: Clone, F: Parser<I>> Parser<I> for Opt<F> {
    type Output = Option<<F as Parser<I>>::Output>;
    type Error = <F as Parser<I>>::Error;
    fn parse(&mut self, i: I) -> IResult<I, Self::Output, Self::Error> {
        match self.p.parse(i.clone()) {
            Ok((i, o)) => Ok((i, Some(o))),
            Err(NErr::Error(_)) => Ok((i, None)),
            Err(e) => Err(e),
        }
    }
}
pub fn opt<I: Clone, E: ParseError<I>, F>(f: F) -> impl Parser<I, Output = Option<<F as Parser<I>>::Output>, Error = E>
where
    F: Parser<I, Error = E>,
{
    Opt { p: f }
}
pub trait Offset {
    fn off(&self, second: &Self) -> usize;
}
impl<'a> Offset for &'a str {
    fn off(&self, second: &Self) -> usize {
        second.as_ptr() as usize - self.as_ptr() as usize
    }
}
pub fn recognize<I: Clone + Offset + Input, E: ParseError<I>, F>(parser: F) -> impl Parser<I, Output = I, Error = E>
where
    F: Parser<I, Error = E>,
{
    Recognize { parser }
}
pub struct Recognize<F> {
    parser: F,
}
impl<I, F> Parser<I> for Recognize<F>
where
    I: Clone + Offset + Input,
    F: Parser<I>,
{
    type Output = I;
    type Error = <F as Parser<I>>::Error;
    fn parse(&mut self, i: I) -> IResult<I, I, Self::Error> {
        let (j, _) = self.parser.parse(i.clone())?;
        let n = i.off(&j);
        Ok(i.split(n))
    }
}
pub fn digit1<T, E: ParseError<T>>(input: T) -> IResult<T, T, E>
where
    T: Input,
    <T as Input>::Item: AsChar,
{
    let mut n = 0;
    while input.at(n).is_some_and(|c| c.ch().is_ascii_digit()) {
        n += 1;
    }
    if n == 0 {
        return Err(NErr::Error(E::from_kind(input, 4)));
    }
    Ok(input.split(n))
}
pub fn char<I, E: ParseError<I>>(c: char) -> impl FnMut(I) -> IResult<I, char, E>
where
    I: Input,
    <I as Input>::Item: AsChar,
{
    move |i: I| match i.at(0).map(|x| x.ch()) {
        Some(x) if x == c => {
            let (r, _) = i.split(1);
            Ok((r, x))
        }
        _ => Err(NErr::Error(E::from_kind(i, 5))),
    }
}
pub struct Many1<F> {
    p: F,
}
impl<I: Clone, F: Parser<I>> Parser<I> for Many1<F> {
    type Output = Vec<<F as Parser<I>>::Output>;
    type Error = <F as Parser<I>>::Error;
    fn parse(&mut self, mut i: I) -> IResult<I, Self::Output, Self::Error> {
        let mut v = vec![];
        match self.p.parse(i.clone()) {
            Err(e) => return Err(e),
            Ok((j, o)) => {
                i = j;
                v.push(o);
            }
        }
        while let Ok((j, o)) = self.p.parse(i.clone()) {
            i = j;
            v.push(o);
        }
        Ok((i, v))
    }
}
pub fn many1<I, F>(f: F) -> impl Parser<I, Output = Vec<<F as Parser<I>>::Output>, Error = <F as Parser<I>>::Error>
where
    I: Clone + Input,
    F: Parser<I>,
{
    Many1 { p: f }
}
pub struct MapRes<F, G> {
    f: F,
    g: G,
}
impl<I, O2, E2, F, G> Parser<I> for MapRes<F, G>
where
    I: Clone,
    <F as Parser<I>>::Error: FromExternalError<I, E2>,
    F: Parser<I>,
    G: FnMut(<F as Parser<I>>::Output) -> Result<O2, E2>,
{
    type Output = O2;
    type Error = <F as Parser<I>>::Error;
    fn parse(&mut self, i: I) -> IResult<I, O2, Self::Error> {
        let (j, o) = self.f.parse(i.clone())?;
        match (self.g)(o) {
            Ok(o) => Ok((j, o)),
            Err(e) => Err(NErr::Error(<F as Parser<I>>::Error::from_external_error(i, 9, e))),
        }
    }
}
pub fn map_res<I: Clone, O, O2, E: FromExternalError<I, E2>, E2, F, G>(
    parser: F,
    f: G,
) -> impl Parser<I, Output = O2, Error = E>
where
    E: ParseError<I>,
    F: Parser<I, Output = O, Error = E>,
    G: FnMut(O) -> Result<O2, E2>,
{
    MapRes { f: parser, g: f }
}
pub struct Sep1<F, G> {
    p: F,
    s: G,
}
impl<I: Clone + Input, E: ParseError<I>, F: Parser<I, Error = E>, G: Parser<I, Error = E>> Parser<I> for Sep1<F, G> {
    type Output = Vec<<F as Parser<I>>::Output>;
    type Error = <F as Parser<I>>::Error;
    fn parse(&mut self, mut i: I) -> IResult<I, Self::Output, Self::Error> {
        let mut v = vec![];
        let (j, o) = self.p.parse(i.clone())?;
        i = j;
        v.push(o);
        loop {
            let Ok((j, _)) = self.s.parse(i.clone()) else {
                return Ok((i, v));
            };
            match self.p.parse(j) {
                Ok((k, o)) => {
                    v.push(o);
                    i = k;
                }
                Err(_) => return Ok((i, v)),
            }
        }
    }
}
pub fn separated_list1<I, E, F, G>(
    separator: G,
    parser: F,
) -> impl Parser<I, Output = Vec<<F as Parser<I>>::Output>, Error = E>
where
    I: Clone + Input,
    F: Parser<I, Error = E>,
    G: Parser<I, Error = E>,
    E: ParseError<I>,
{
    Sep1 {
        p: parser,
        s: separator,
    }
}
fn space1<T, E: ParseError<T>>(input: T) -> IResult<T, T, E>
where
    T: Input,
    <T as Input>::Item: AsChar,
{
    let mut n = 0;
    while input.at(n).is_some_and(|c| c.ch() == ' ') {
        n += 1;
    }
    if n == 0 {
        return Err(NErr::Error(E::from_kind(input, 7)));
    }
    Ok(input.split(n))
}
fn header(input: &str) -> IResult<&str, ()> {
    let (input, _) = delimited(space0, tag("film"), line_ending).parse(input)?;
    Ok((input, ()))
}
// (the bindings of the bounds pass a parser's types on)
fn dd<I, O, E: ParseError<I>, F, G, H>(first: F, second: G, third: H) -> impl Parser<I, Output = O, Error = E>
where
    F: Parser<I, Error = E>,
    G: Parser<I, Output = O, Error = E>,
    H: Parser<I, Error = E>,
{
    preceded(first, Terminated { f: second, g: third })
}
fn header_by_dd(input: &str) -> IResult<&str, &str> {
    dd(space0, tag("film"), line_ending).parse(input)
}
fn turbofish(input: &str) -> IResult<&str, &str> {
    dd(
        space0::<&str, Er<&str>>,
        tag::<&str, &str, Er<&str>>("film"),
        line_ending::<&str, Er<&str>>,
    )
    .parse(input)
}
fn closures(input: &str) -> IResult<&str, &str> {
    preceded(
        |i| space0::<&str, Er<&str>>(i),
        Terminated {
            f: |i| space0::<&str, Er<&str>>(i),
            g: |i| line_ending::<&str, Er<&str>>(i),
        },
    )
    .parse(input)
}
fn chars(i: &str) -> IResult<&str, char> {
    preceded(ch('-'), ch('a')).parse(i)
}
fn number(i: &str) -> IResult<&str, &str> {
    recognize(preceded(opt(char('-')), digit1)).parse(i)
}
fn one(i: &str) -> IResult<&str, &str> {
    digit1(i)
}
fn list(i: &str) -> IResult<&str, Vec<&str>> {
    separated_list1(space1, one).parse(i)
}
fn error_of<I, E: ParseError<I>, F: Parser<I, Error = E>>(mut f: F, i: I) -> Option<E> {
    match f.parse(i) {
        Ok(_) => None,
        Err(NErr::Error(e)) => Some(e),
        Err(_) => None,
    }
}
fn no_error(input: &str) -> Option<Er<&str>> {
    error_of(space0, input)
}
fn main() {
    println!("{:?} {:?}", header("  film\nx"), header("film"));
    println!("{:?} {:?}", header_by_dd("  film\nx"), header_by_dd("film"));
    println!("{:?} {:?}", turbofish("  film\nx"), turbofish("film"));
    println!("{:?} {:?}", closures("  \nx"), closures("film"));
    println!("{:?} {:?}", chars("-ab"), chars("b"));
    println!("{:?} {:?} {:?}", number("-12a"), number("3"), number("b"));
    println!("{:?} {:?} {:?}", list("12 4  5"), list("3"), list("b"));
    println!("{:?} {:?}", no_error("  film\nx"), no_error("fil"));
}
