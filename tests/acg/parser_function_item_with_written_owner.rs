#[derive(Debug)]
struct ParseError;

trait Parser {
    type Output;
    fn parse(self, input: &str) -> Result<Self::Output, ParseError>;
}

impl<T, F: FnOnce(&str) -> Result<T, ParseError>> Parser for F {
    type Output = T;

    fn parse(self, input: &str) -> Result<T, ParseError> {
        self(input)
    }
}

trait Fragment {
    fn from_input(input: &str) -> Self;
}

struct Literal(u32);

impl Fragment for Literal {
    fn from_input(input: &str) -> Self {
        Literal(input.parse().unwrap())
    }
}

impl Literal {
    fn value<T: From<u32>>(&self) -> Result<T, ParseError> {
        Ok(T::from(self.0))
    }
}

struct Arguments<T>(Vec<T>);

impl<T: Fragment> Arguments<T> {
    fn parse_terminated(input: &str) -> Result<Self, ParseError> {
        Ok(Arguments(vec![T::from_input(input)]))
    }
}

struct Meta;

impl Meta {
    fn parse_args_with<P: Parser>(&self, parser: P) -> Result<P::Output, ParseError> {
        parser.parse("40")
    }
}

fn values() -> Result<Option<Vec<u32>>, ParseError> {
    Ok(Some(
        Meta.parse_args_with(Arguments::<Literal>::parse_terminated)?
            .0
            .iter()
            .map(Literal::value)
            .collect::<Result<Vec<_>, _>>()?,
    ))
}

fn main() {
    println!("{:?}", values());
}
