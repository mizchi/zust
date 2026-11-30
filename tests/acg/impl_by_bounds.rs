// Of impls for one self type, the one whose parameters' bounds hold of it: `impl Parse for Option<Label>` beside
// `impl<T: Parse + Token> Parse for Option<T>` (syn), through a trait call, a generic fn and a qualified path
trait Token {}
trait Parse: Sized {
    fn parse(n: u8) -> Self;
}
struct Kw;
impl Token for Kw {}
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
fn twice<T: Parse>(n: u8) -> (T, T) {
    (T::parse(n), T::parse(n + 1))
}
fn main() {
    let a: Option<Kw> = Parse::parse(1);
    let b: Option<Label> = Parse::parse(1);
    let c: (Option<Label>, Option<Label>) = twice(1);
    let d: Option<Label> = <Option<Label> as Parse>::parse(3);
    println!("{} {} {} {} {}", a.is_some(), b.is_some(), c.0.is_some(), c.1.is_some(), d.map_or(0, |l| l.0));
}
