// `T::parse` of a type parameter `T: Parse` as a value, passed to a trait's method of a blanket impl for closures
// (syn's `Parser::parse_str(T::parse, s)`), with T an impl's own generic type too (`Box<T>`)
type PS<'a> = &'a str;

trait Parse: Sized {
    fn parse(input: PS) -> Result<Self, String>;
}

struct Num(u32);

impl Parse for Num {
    fn parse(input: PS) -> Result<Self, String> {
        input.trim().parse().map(Num).map_err(|_| "bad".to_string())
    }
}

impl<T: Parse> Parse for Box<T> {
    fn parse(input: PS) -> Result<Self, String> {
        T::parse(input).map(Box::new)
    }
}

trait Parser: Sized {
    type Output;
    fn parse2(self, s: &str) -> Result<Self::Output, String>;
    fn parse_str(self, s: &str) -> Result<Self::Output, String> {
        self.parse2(s)
    }
}

impl<F, T> Parser for F
where
    F: FnOnce(PS) -> Result<T, String>,
{
    type Output = T;
    fn parse2(self, s: &str) -> Result<T, String> {
        self(s)
    }
}

fn parse_str<T: Parse>(s: &str) -> Result<T, String> {
    Parser::parse_str(T::parse, s)
}

fn call<R>(f: fn(&str) -> R, s: &str) -> R {
    f(s)
}

fn by_ptr<T: Parse>(s: &str) -> Result<T, String> {
    let f = T::parse;
    let g = call(T::parse, s);
    f(s).and(g)
}

trait Build {
    fn make() -> u8 { 7 }
}

struct DefaultBuild;
impl Build for DefaultBuild {}

struct ExplicitBuild;
impl Build for ExplicitBuild {
    fn make() -> u8 { 9 }
}

fn build_with<T: Build>() -> u8 {
    let make = T::make;
    make()
}

fn main() {
    assert_eq!(build_with::<DefaultBuild>(), 7);
    assert_eq!(build_with::<ExplicitBuild>(), 9);
    let n: Num = parse_str(" 42 ").unwrap();
    let b: Box<Num> = parse_str("7").unwrap();
    let e = parse_str::<Num>("x").err();
    let m: Num = by_ptr("5").unwrap();
    println!("{} {} {:?} {}", n.0, b.0, e, m.0);
}
