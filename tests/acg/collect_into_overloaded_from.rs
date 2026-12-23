use std::borrow::Cow;
struct Span<'a>(Cow<'a, str>);
impl<'a> From<&'a str> for Span<'a> {
    fn from(n: &'a str) -> Self {
        Span(Cow::Borrowed(n))
    }
}
struct Line<'a>(Vec<Span<'a>>);
impl From<String> for Line<'_> {
    fn from(v: String) -> Self {
        Self(vec![Span(Cow::Owned(v))])
    }
}
impl<'a> From<Vec<Span<'a>>> for Line<'a> {
    fn from(v: Vec<Span<'a>>) -> Self {
        Self(v)
    }
}
impl<'a, T> FromIterator<T> for Line<'a>
where
    T: Into<Span<'a>>,
{
    fn from_iter<I: IntoIterator<Item = T>>(iter: I) -> Self {
        Self::from(iter.into_iter().map(Into::into).collect::<Vec<_>>())
    }
}
fn main() {
    let l: Line = [Span::from("hello")].into_iter().collect();
    println!("{}", l.0[0].0);
}
