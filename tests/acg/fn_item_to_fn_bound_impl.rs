// A fn item given to a trait's method by its path, where the trait's impl is for every `F: FnOnce(..) -> R<T>`:
// the impl's T is what the fn returns (syn's `Parser::parse2(T::parse, tokens)`).
mod parse {
    pub struct Buf<'a>(pub &'a str);
    pub type Stream<'a> = &'a Buf<'a>;
    pub type Result<T> = std::result::Result<T, String>;
    pub trait Parser: Sized {
        type Output;
        fn parse2(self, s: &str) -> Result<Self::Output>;
        fn parse_str(self, s: &str) -> Result<Self::Output> {
            self.parse2(s)
        }
    }
    impl<F, T> Parser for F
    where
        F: FnOnce(Stream) -> Result<T>,
    {
        type Output = T;
        fn parse2(self, s: &str) -> Result<T> {
            let b = Buf(s);
            self(&b)
        }
    }
    pub trait Parse: Sized {
        fn parse(input: Stream) -> Result<Self>;
    }
    impl Parse for u32 {
        fn parse(input: Stream) -> Result<u32> {
            input.0.parse().map_err(|_| "bad".to_string())
        }
    }
}
pub fn stream2<T: parse::Parse>(s: &str) -> parse::Result<T> {
    parse::Parser::parse2(T::parse, s)
}
pub fn stream_str<T: parse::Parse>(s: &str) -> parse::Result<T> {
    parse::Parser::parse_str(T::parse, s)
}
trait Parser: Sized {
    type Output;
    fn parse2(self, s: &str) -> Option<Self::Output>;
    fn parse_str(self, s: &str) -> Option<Self::Output> {
        self.parse2(s)
    }
}
impl<F, T> Parser for F
where
    F: FnOnce(&str) -> Option<T>,
{
    type Output = T;
    fn parse2(self, s: &str) -> Option<T> {
        self(s)
    }
}
trait Parse: Sized {
    fn parse(s: &str) -> Option<Self>;
}
impl Parse for u32 {
    fn parse(s: &str) -> Option<u32> {
        s.parse().ok()
    }
}
fn parse2<T: Parse>(s: &str) -> Option<T> {
    Parser::parse2(T::parse, s)
}
fn parse_str<T: Parse>(s: &str) -> Option<T> {
    Parser::parse_str(T::parse, s)
}
fn main() {
    println!("{:?} {:?} {:?}", stream2::<u32>("12"), stream_str::<u32>("13"), stream2::<u32>("x"));
    println!("{:?} {:?}", parse2::<u32>("12"), parse_str::<u32>("13"));
    println!("{:?}", Parser::parse2(|s: &str| Some(s.len()), "abc"));
}
