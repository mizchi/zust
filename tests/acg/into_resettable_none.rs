#[derive(Debug, Clone, PartialEq)]
pub struct Styled(String);
impl From<&'static str> for Styled { fn from(s: &'static str) -> Self { Styled(s.to_string()) } }
#[derive(Debug, Clone, PartialEq)]
pub struct OsS(String);
impl From<&'static str> for OsS { fn from(s: &'static str) -> Self { OsS(s.to_string()) } }
#[derive(Debug)]
pub enum Resettable<T> { Value(T), Reset }
impl<T> Resettable<T> { fn into_option(self) -> Option<T> { match self { Resettable::Value(t) => Some(t), Resettable::Reset => None } } }
pub trait IntoResettable<T> { fn into_resettable(self) -> Resettable<T>; }
impl IntoResettable<char> for Option<char> {
    fn into_resettable(self) -> Resettable<char> { match self { Some(c) => Resettable::Value(c), None => Resettable::Reset } }
}
impl IntoResettable<Styled> for Option<&'static str> {
    fn into_resettable(self) -> Resettable<Styled> { match self { Some(s) => Resettable::Value(s.into()), None => Resettable::Reset } }
}
impl IntoResettable<OsS> for Option<&'static str> {
    fn into_resettable(self) -> Resettable<OsS> { match self { Some(s) => Resettable::Value(s.into()), None => Resettable::Reset } }
}
impl<I: Into<Styled>> IntoResettable<Styled> for I {
    fn into_resettable(self) -> Resettable<Styled> { Resettable::Value(self.into()) }
}
impl<I: Into<OsS>> IntoResettable<OsS> for I {
    fn into_resettable(self) -> Resettable<OsS> { Resettable::Value(self.into()) }
}
struct Arg { help: Option<Styled>, os: Option<OsS>, short: Option<char> }
impl Arg {
    fn long_help(mut self, h: impl IntoResettable<Styled>) -> Self { self.help = h.into_resettable().into_option(); self }
    fn os(mut self, h: impl IntoResettable<OsS>) -> Self { self.os = h.into_resettable().into_option(); self }
    fn short(mut self, c: impl IntoResettable<char>) -> Self { self.short = c.into_resettable().into_option(); self }
}
fn main() {
    let a = Arg { help: Some(Styled("x".into())), os: None, short: None }.long_help(None).os("o").short(Some('v'));
    println!("{:?} {:?} {:?}", a.help, a.os, a.short);
    let b = Arg { help: None, os: Some(OsS("q".into())), short: Some('z') }.long_help("lh").os(None).short(None);
    println!("{:?} {:?} {:?}", b.help, b.os, b.short);
}
