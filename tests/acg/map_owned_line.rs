use std::borrow::Cow;
struct Line<'a>(Cow<'a, str>);
impl<'a> From<String> for Line<'a> {
    fn from(v: String) -> Self {
        Self(Cow::Owned(v))
    }
}
impl<'a> From<&'a str> for Line<'a> {
    fn from(v: &'a str) -> Self {
        Self(Cow::Borrowed(v))
    }
}
fn lines<'a>(s: String) -> Vec<Line<'a>> {
    s.lines().map(|l| Line::from(l.to_owned())).collect()
}
fn main() {
    let ls = lines("a\nb".into());
    println!("{}", ls[1].0);
}
