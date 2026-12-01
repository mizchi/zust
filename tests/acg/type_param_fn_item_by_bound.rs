// `T::parse` of `T: Parse` as a value and in `Parser::parse_str(T::parse, s)`: Parse's fn, not the blanket
// `impl<F: FnOnce(ParseStream) -> Result<T>> Parser for F`'s own `parse` (syn's lib.rs / parse.rs)
mod parse {
    pub struct ParseBuffer {
        pub v: u8,
    }
    pub type ParseStream<'a> = &'a ParseBuffer;
    pub trait Parse: Sized {
        fn parse(input: ParseStream) -> Result<Self, String>;
    }
    pub trait Parser: Sized {
        type Output;
        fn parse2(self, v: u8) -> Result<Self::Output, String>;
        fn parse(self, v: u8) -> Result<Self::Output, String> {
            self.parse2(v)
        }
        fn parse_str(self, s: &str) -> Result<Self::Output, String> {
            self.parse2(s.len() as u8)
        }
    }
    impl<F, T> Parser for F
    where
        F: FnOnce(ParseStream) -> Result<T, String>,
    {
        type Output = T;
        fn parse2(self, v: u8) -> Result<T, String> {
            self(&ParseBuffer { v })
        }
    }
    impl ParseBuffer {
        pub fn parse<T: Parse>(&self) -> Result<T, String> {
            T::parse(self)
        }
    }
    pub(crate) fn parse_scoped<T: Parse>(v: u8) -> Result<T, String> {
        let parser = T::parse;
        parser.parse2(v)
    }
}
pub fn parse_str<T: parse::Parse>(s: &str) -> Result<T, String> {
    parse::Parser::parse_str(T::parse, s)
}
#[derive(Debug)]
struct Num(u8);
impl parse::Parse for Num {
    fn parse(input: parse::ParseStream) -> Result<Self, String> {
        Ok(Num(input.v))
    }
}
fn main() {
    let a: Result<Num, String> = parse_str("abcd");
    let b: Result<Num, String> = parse::parse_scoped(9);
    let c: Result<Num, String> = parse::ParseBuffer { v: 2 }.parse();
    println!("{:?} {:?} {:?}", a, b, c);
}
