type ParseResult<T> = Result<T, ()>;

struct Stream(u32);

trait Parser: Sized {
    type Output;
    fn parse(self, input: &Stream) -> ParseResult<Self::Output>;
}

impl<F, T> Parser for F
where
    F: FnOnce(&Stream) -> ParseResult<T>,
{
    type Output = T;
    fn parse(self, input: &Stream) -> ParseResult<T> {
        self(input)
    }
}

struct Driver;

impl Driver {
    fn parse_args_with<F: Parser>(&self, parser: F) -> ParseResult<F::Output> {
        parser.parse(&Stream(4))
    }
}

fn produce(driver: &Driver) -> ParseResult<()> {
    driver.parse_args_with(|input: &Stream| -> ParseResult<()> {
        assert_eq!(input.0, 4);
        Ok(())
    })
}

fn main() {
    produce(&Driver).unwrap();
}
