struct Tagged<T, P>(T, P);

impl<T: Default, P: Default> Tagged<T, P> {
    fn parse_terminated(_: u8) -> Result<Self, ()> {
        Ok(Tagged(T::default(), P::default()))
    }
}

trait Parser {
    type Output;
    fn parse(self, input: u8) -> Result<Self::Output, ()>;
}

impl<F: FnOnce(u8) -> Result<T, ()>, T> Parser for F {
    type Output = T;
    fn parse(self, input: u8) -> Result<T, ()> {
        self(input)
    }
}

struct Input;

impl Input {
    fn parse_args_with<F: Parser>(&self, parser: F) -> Result<F::Output, ()> {
        parser.parse(4)
    }
}

#[derive(Debug)]
struct ParseError;

impl From<()> for ParseError {
    fn from(_: ()) -> Self {
        ParseError
    }
}

fn take(value: &Tagged<u8, u16>) -> u16 {
    value.0 as u16 + value.1 + 7
}

fn read() -> Result<u16, ParseError> {
    Ok(take(&Input.parse_args_with(Tagged::parse_terminated)?))
}

fn main() {
    let parsed: Result<Tagged<u8, u16>, ()> = Input.parse_args_with(Tagged::parse_terminated);
    let Tagged(a, b) = parsed.unwrap();
    println!("{a} {b}");
    println!("{}", read().unwrap());
}
