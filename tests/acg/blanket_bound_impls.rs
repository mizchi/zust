// Impls that a blanket impl's bounds keep apart (syn's Token / Parse / ParseQuote): `impl<T: CustomToken> Token for T`
// is no Token for Label, and `impl<T: Parse> Parse for Box<T>` no Parse for Box<Pat>
trait CustomToken {
    fn name() -> &'static str;
}
trait Token {
    fn display() -> &'static str;
}
impl<T: CustomToken> Token for T {
    fn display() -> &'static str {
        T::name()
    }
}
trait Parse: Sized {
    fn parse(n: u8) -> Self;
}
struct Kw;
impl CustomToken for Kw {
    fn name() -> &'static str {
        "kw"
    }
}
impl Parse for Kw {
    fn parse(_: u8) -> Self {
        Kw
    }
}
impl<T: Parse + Token> Parse for Option<T> {
    fn parse(n: u8) -> Self {
        if n > 0 { Some(T::parse(n)) } else { None }
    }
}
struct Label(u8);
impl Parse for Label {
    fn parse(n: u8) -> Self {
        Label(n)
    }
}
impl Parse for Option<Label> {
    fn parse(n: u8) -> Self {
        if n > 1 { Some(Label(n)) } else { None }
    }
}
trait ParseQuote: Sized {
    fn quote(n: u8) -> Self;
}
impl<T: Parse> ParseQuote for T {
    fn quote(n: u8) -> Self {
        T::parse(n)
    }
}
impl<T: Parse> Parse for Box<T> {
    fn parse(n: u8) -> Self {
        Box::new(T::parse(n))
    }
}
struct Pat(u8);
impl ParseQuote for Box<Pat> {
    fn quote(n: u8) -> Self {
        Box::new(Pat(n + 1))
    }
}
fn main() {
    let a: Option<Kw> = Parse::parse(1);
    let b: Option<Label> = Parse::parse(1);
    let c: Option<Label> = ParseQuote::quote(2);
    let d: Box<Pat> = ParseQuote::quote(4);
    let e: Box<Label> = ParseQuote::quote(7);
    println!("{} {} {} {} {} {}", a.is_some(), b.is_some(), c.map_or(0, |l| l.0), d.0, e.0, <Kw as Token>::display());
}
