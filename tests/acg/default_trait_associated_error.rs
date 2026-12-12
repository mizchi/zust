trait Input {}

impl Input for u16 {}

trait ParserError<I: Input> {
    type Inner;
    fn into_inner(self) -> Self::Inner;
}

#[derive(Debug)]
struct Context<C>(C);

impl<I: Input, C> ParserError<I> for Context<C> {
    type Inner = Self;
    fn into_inner(self) -> Self { self }
}

#[derive(Debug)]
struct ParseError<I, E>(I, E);

trait Parser<I, O, E> {
    fn parse_next(&mut self, input: &mut I) -> Result<O, E>;

    fn parse(&mut self, mut input: I) -> Result<O, ParseError<I, <E as ParserError<I>>::Inner>>
    where
        I: Input,
        E: ParserError<I>,
        <E as ParserError<I>>::Inner: ParserError<I>,
    {
        let result = self.parse_next(&mut input).map_err(|e| ParseError(input, e.into_inner()))?;
        Ok(result)
    }
}

struct First;

impl Parser<u16, usize, Context<u32>> for First {
    fn parse_next(&mut self, input: &mut u16) -> Result<usize, Context<u32>> {
        if *input == 0 { Err(Context(3)) } else { Ok(*input as usize + 2) }
    }
}

fn main() {
    println!("{}", First.parse(5u16).unwrap());
    let ParseError(input, Context(code)) = First.parse(0u16).unwrap_err();
    println!("{input} {code}");
}
