#[derive(Clone, Copy, Debug)]
struct C(u16);
impl From<u16> for C {
    fn from(x: u16) -> C {
        C(x)
    }
}
struct Layout(Vec<C>);
impl Layout {
    fn new<I: IntoIterator>(x: I) -> Self
    where
        I::Item: Into<C>,
    {
        Self(x.into_iter().map(Into::into).collect())
    }
    fn horizontal<I>(x: I) -> Self
    where
        I: IntoIterator,
        I::Item: Into<C>,
    {
        Self::new(x.into_iter().map(Into::into))
    }
}
fn main() {
    println!("{:?}", Layout::horizontal([C(2), C(3)]).0);
    println!("{:?}", Layout::horizontal([2u16, 3]).0);
}
