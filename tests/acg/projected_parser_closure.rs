type Parsed<T> = Result<T, u8>;
type ParseStream<'a> = &'a Buffer<'a>;

struct Buffer<'a>(&'a u8);

trait SynParser: Sized {
    type Output;
    fn parse(self, input: ParseStream<'_>) -> Parsed<Self::Output>;
}

impl<F, T> SynParser for F
where F: FnOnce(ParseStream<'_>) -> Parsed<T>,
{
    type Output = T;
    fn parse(self, input: ParseStream<'_>) -> Parsed<T> { self(input) }
}

struct Attribute(u8);
impl Attribute {
    fn parse_args_with<F: SynParser>(&self, parser: F) -> Parsed<F::Output> {
        parser.parse(&Buffer(&self.0))
    }
}

trait Parse: Sized {
    fn parse(input: ParseStream<'_>) -> Parsed<Self>;
}

trait Parser {
    fn read<T: Parse + std::any::Any>(&self, input: ParseStream<'_>) -> Parsed<T> {
        T::parse(input)
    }
}
impl Parser for () {}

trait ParseMultiple: Parse + Sized + 'static {
    fn parse_attr_with<P: Parser>(attribute: &Attribute, parser: &P) -> Parsed<Self> {
        attribute.parse_args_with(|ps: ParseStream<'_>| parser.read(ps))
    }
}

struct Value(u8);
impl Parse for Value {
    fn parse(input: ParseStream<'_>) -> Parsed<Self> {
        if *input.0 == 0 { Err(9) } else { Ok(Value(*input.0)) }
    }
}
impl ParseMultiple for Value {}

fn main() {
    println!("{}", Value::parse_attr_with(&Attribute(4), &()).unwrap().0);
    println!("{}", Value::parse_attr_with(&Attribute(0), &()).err().unwrap());
}
