const NONE: [u8; 0] = [];
struct Dirs<T, I: IntoIterator<Item = T>>(I);
struct Bundle<X, A: IntoIterator<Item = X>, Y, B: IntoIterator<Item = Y>> {
    inputs: A,
    outputs: B,
}
impl<X, A: IntoIterator<Item = X>> From<A> for Bundle<X, A, u8, [u8; 0]> {
    fn from(a: A) -> Self {
        Bundle {
            inputs: a,
            outputs: [],
        }
    }
}
impl<X, A: IntoIterator<Item = X>> From<Dirs<X, A>> for Bundle<X, A, u8, [u8; 0]> {
    fn from(a: Dirs<X, A>) -> Self {
        Bundle {
            inputs: a.0,
            outputs: [],
        }
    }
}
impl<Y, B: IntoIterator<Item = Y>> From<Include<Y, B>> for Bundle<u8, [u8; 0], Y, B> {
    fn from(a: Include<Y, B>) -> Self {
        Both(NONE, a.0).into()
    }
}
struct Both<X, A: IntoIterator<Item = X>, Y, B: IntoIterator<Item = Y>>(A, B);
impl<X, A: IntoIterator<Item = X>, Y, B: IntoIterator<Item = Y>> From<Both<X, A, Y, B>>
    for Bundle<X, A, Y, B>
{
    fn from(a: Both<X, A, Y, B>) -> Self {
        Bundle {
            inputs: a.0,
            outputs: a.1,
        }
    }
}
struct Include<Y, B: IntoIterator<Item = Y>>(B);
fn go<X, A: IntoIterator<Item = X>, Y, B: IntoIterator<Item = Y>, P: Into<Bundle<X, A, Y, B>>>(
    p: P,
) {
    let b = p.into();
    println!(
        "{} {}",
        b.inputs.into_iter().count(),
        b.outputs.into_iter().count()
    );
}
fn main() {
    go(Include([55u16]));
}
