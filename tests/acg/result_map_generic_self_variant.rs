#[derive(Debug)]
struct ParseError(u8);
type ParseResult<T> = Result<T, ParseError>;

enum Either<L, R> { Left(L), Right(R) }

trait Parse: Sized {
    fn parse_with<P: Copy>(input: u8, parser: &P) -> ParseResult<Self>;
}

impl<L: Parse, R: Parse> Parse for Either<L, R> {
    fn parse_with<P: Copy>(input: u8, parser: &P) -> ParseResult<Self> {
        L::parse_with(input, parser).map(|left| Self::Left(left))
            .or_else(|_| R::parse_with(input, parser).map(|right| Self::Right(right)))
    }
}

struct Left(u8);
impl Parse for Left {
    fn parse_with<P: Copy>(input: u8, _: &P) -> ParseResult<Self> {
        if input % 2 == 0 { Ok(Left(input)) } else { Err(ParseError(input)) }
    }
}
struct Right(u8);
impl Parse for Right {
    fn parse_with<P: Copy>(input: u8, _: &P) -> ParseResult<Self> {
        if input < 7 { Ok(Right(input + 1)) } else { Err(ParseError(input)) }
    }
}
fn show(value: ParseResult<Either<Left, Right>>) {
    match value {
        Ok(Either::Left(x)) => println!("left {}", x.0),
        Ok(Either::Right(x)) => println!("right {}", x.0),
        Err(e) => println!("error {}", e.0),
    }
}
fn main() {
    show(Either::<Left, Right>::parse_with(2, &()));
    show(Either::<Left, Right>::parse_with(3, &()));
    show(Either::<Left, Right>::parse_with(7, &()));
}
