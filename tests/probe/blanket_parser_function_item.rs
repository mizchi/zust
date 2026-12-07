trait Parse: Sized {
    fn parse(input: &u32) -> Result<Self, ()>;
}

trait ParseQuote: Sized {
    fn parse_quote(input: &u32) -> Result<Self, ()>;
}

impl Parse for u32 {
    fn parse(input: &u32) -> Result<Self, ()> {
        Ok(*input + 1)
    }
}

impl<T: Parse> ParseQuote for T {
    fn parse_quote(input: &u32) -> Result<Self, ()> {
        T::parse(input)
    }
}

trait Parser {
    type Output;
    fn run(self, input: &u32) -> Result<Self::Output, ()>;
}

impl<F, T> Parser for F
where
    F: FnOnce(&u32) -> Result<T, ()>,
{
    type Output = T;

    fn run(self, input: &u32) -> Result<T, ()> {
        self(input)
    }
}

#[track_caller]
fn read<T: ParseQuote>(input: &u32) -> T {
    let parser = T::parse_quote;
    match (parser).run(input) {
        Ok(value) => value,
        Err(()) => panic!("parse failed"),
    }
}

fn main() {
    assert_eq!(read::<u32>(&41), 42);
    assert_eq!(u32::parse.run(&41), Ok(42));
}
