trait Stream {
    type Slice;
    fn offset(&self) -> usize;
    fn tail(&mut self) -> Self::Slice;
}

impl Stream for u16 {
    type Slice = u8;
    fn offset(&self) -> usize { (*self == 0) as usize }
    fn tail(&mut self) -> u8 { *self as u8 + 2 }
}

trait ParserError<I> {
    fn from_input(input: &I) -> Self;
}

impl ParserError<u16> for u32 {
    fn from_input(_: &u16) -> Self { 3 }
}

trait Parser<I, O, E> {
    fn parse_next(&mut self, input: &mut I) -> Result<O, E>;
}

impl<I, O, E, F> Parser<I, O, E> for F
where
    F: FnMut(&mut I) -> Result<O, E>,
{
    fn parse_next(&mut self, input: &mut I) -> Result<O, E> {
        self(input)
    }
}

fn trace<I, O, E, P: Parser<I, O, E>>(_: &str, parser: P) -> impl Parser<I, O, E> {
    parser
}

fn end<I: Stream, E: ParserError<I>>(input: &mut I) -> Result<I::Slice, E> {
    if input.offset() != 0 {
        let error: Result<I::Slice, E> = trace("error", |input: &mut I| {
            Err(ParserError::from_input(input))
        }).parse_next(input);
        return error;
    }
    trace("end", |input: &mut I| Ok(input.tail())).parse_next(input)
}

fn main() {
    println!("{} {}", end::<_, u32>(&mut 5u16).unwrap(), end::<_, u32>(&mut 0u16).unwrap_err());
}
