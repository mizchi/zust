trait S {
    type Error;
    fn value(self) -> Self::Error;
}
struct R;
impl S for R {
    type Error = u8;
    fn value(self) -> u8 {
        5
    }
}
fn conv<I: S, E, F: FnOnce(I::Error) -> E>(i: I, f: F) -> E {
    f(i.value())
}
fn wrap<I: S>(i: I)
where
    I::Error: Into<u32>,
{
    let out = conv(i, Into::into);
    println!("{}", out);
}
fn main() {
    wrap(R)
}
