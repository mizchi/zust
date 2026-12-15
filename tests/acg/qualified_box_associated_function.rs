// Qualified associated functions select by trait and boxed type even when the names share `Box::parse`.
struct Pattern(u8);
struct OtherPattern(u16);

trait Parse {
    fn parse() -> Self;
}

impl<T: Parse> Parse for Box<T> {
    fn parse() -> Self {
        Box::new(T::parse())
    }
}

trait ParseQuote {
    fn parse() -> Self;
}

impl ParseQuote for Box<OtherPattern> {
    fn parse() -> Self {
        Box::new(OtherPattern(205))
    }
}

impl ParseQuote for Box<Pattern> {
    fn parse() -> Self {
        Box::new(Pattern(71))
    }
}

fn parse_quote<T: ParseQuote>() -> T {
    let parse = T::parse;
    parse()
}

trait Erased {}

trait Describe {
    fn tag() -> u8;
}

impl<T> Describe for Box<T> {
    fn tag() -> u8 {
        1
    }
}

impl Describe for Box<dyn Erased> {
    fn tag() -> u8 {
        2
    }
}

fn main() {
    let parse = <Box<Pattern> as ParseQuote>::parse;
    assert_eq!(parse().0, 71);
    assert_eq!(parse_quote::<Box<Pattern>>().0, 71);
    assert_eq!(parse_quote::<Box<OtherPattern>>().0, 205);

    let describe = <Box<dyn Erased> as Describe>::tag;
    assert_eq!(describe(), 2);
}
