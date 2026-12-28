// A receiver whose type is an `impl FnMut(I) -> IResult<I, O, E>` that is still open: nom's `char('-').parse(input)`,
// whose I and E only the argument and the fn's result give.

trait ParseError<I>: Sized {
    fn new(i: I) -> Self;
}
#[derive(Debug)]
struct Error<I>(I);
impl<I> ParseError<I> for Error<I> {
    fn new(i: I) -> Self {
        Error(i)
    }
}
#[derive(Debug)]
enum Err<F, E = F> {
    #[allow(dead_code)]
    Inc(u8),
    Error(E),
    #[allow(dead_code)]
    Failure(F),
}
type IResult<I, O, E = Error<I>> = Result<(I, O), self::Err<E>>;
trait Parser<Input> {
    type Output;
    type Error: ParseError<Input>;
    fn parse(&mut self, input: Input) -> IResult<Input, Self::Output, Self::Error> {
        self.process(input)
    }
    fn process(&mut self, input: Input) -> IResult<Input, Self::Output, Self::Error>;
}
impl<I, O, E: ParseError<I>, F> Parser<I> for F
where
    F: FnMut(I) -> IResult<I, O, E>,
{
    type Output = O;
    type Error = E;
    fn process(&mut self, i: I) -> IResult<I, O, E> {
        self(i)
    }
}
trait Input: Clone + Sized {
    type Item;
    fn split(&self) -> Option<(Self, Self::Item)>;
}
impl<'a> Input for &'a str {
    type Item = char;
    fn split(&self) -> Option<(Self, char)> {
        let c = self.chars().next()?;
        Some((&self[c.len_utf8()..], c))
    }
}
trait AsChar: Copy {
    fn as_char(self) -> char;
}
impl AsChar for char {
    fn as_char(self) -> char {
        self
    }
}
fn char<I, Error: ParseError<I>>(c: char) -> impl FnMut(I) -> IResult<I, char, Error>
where
    I: Input,
    <I as Input>::Item: AsChar,
{
    move |i: I| match i.split() {
        Some((r, d)) if d.as_char() == c => Ok((r, c)),
        _ => Result::Err(self::Err::Error(Error::new(i))),
    }
}
fn dash<I: Input, E: ParseError<I>>(c: char) -> impl FnMut(I) -> IResult<I, char, E> {
    let p = c;
    move |i: I| match i.split() {
        Some((r, _)) => Ok((r, p)),
        None => Result::Err(self::Err::Error(E::new(i))),
    }
}
fn through<I: Input, E: ParseError<I>>(c: char) -> impl FnMut(I) -> IResult<I, char, E>
where
    <I as Input>::Item: AsChar,
{
    let mut p = chr(c);
    move |i: I| p.process(i)
}
struct Ch<E> {
    c: char,
    e: std::marker::PhantomData<E>,
}
impl<I, Error: ParseError<I>> Parser<I> for Ch<Error>
where
    I: Input,
    <I as Input>::Item: AsChar,
{
    type Output = char;
    type Error = Error;
    fn process(&mut self, i: I) -> IResult<I, char, Error> {
        let _ = &self.e;
        match i.split() {
            Some((r, _)) => Ok((r, self.c)),
            _ => Result::Err(self::Err::Error(Error::new(i))),
        }
    }
}
fn chr<I, Error: ParseError<I>>(c: char) -> impl Parser<I, Output = char, Error = Error>
where
    I: Input,
    <I as Input>::Item: AsChar,
{
    Ch {
        c,
        e: std::marker::PhantomData,
    }
}

/// The fn itself is the parser
fn dash_of<I: Input, E: ParseError<I>>(i: I) -> IResult<I, char, E> {
    match i.split() {
        Some((r, _)) => Ok((r, '-')),
        None => Result::Err(self::Err::Error(E::new(i))),
    }
}
fn by_item(input: &str) -> IResult<&str, char> {
    char('-').parse(input)
}
fn by_capture(input: &str) -> IResult<&str, char> {
    dash('-').parse(input)
}
fn with_the_input_written(input: &str) -> IResult<&str, char> {
    dash::<&str, _>('-').parse(input)
}
fn by_fn_item(input: &str) -> IResult<&str, char> {
    dash_of.parse(input)
}
fn by_inner_parser(input: &str) -> IResult<&str, char> {
    through('-').parse(input)
}
fn with_all_written(input: &str) -> IResult<&str, char> {
    through::<&str, Error<&str>>('-').parse(input)
}
fn called(input: &str) -> IResult<&str, char> {
    through('-')(input)
}
fn called_from_a_local(input: &str) -> IResult<&str, char> {
    let mut d = through('-');
    let r = d(input);
    r
}
fn main() {
    println!("{:?} {:?}", by_item("-12"), by_item("12"));
    println!("{:?} {:?}", by_capture("-12"), by_capture(""));
    println!("{:?} {:?}", with_the_input_written("-12"), with_the_input_written(""));
    println!("{:?} {:?}", by_fn_item("-12"), by_fn_item(""));
    println!("{:?} {:?}", by_inner_parser("-12"), by_inner_parser(""));
    println!("{:?} {:?}", with_all_written("-12"), with_all_written(""));
    println!("{:?} {:?}", called("-12"), called(""));
    println!("{:?} {:?}", called_from_a_local("-12"), called_from_a_local(""));
}
