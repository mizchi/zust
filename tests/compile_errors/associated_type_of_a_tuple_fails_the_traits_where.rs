trait X<T>
where
    T: X<T>,
    <T as X<T>>::U: Clone,
{
    type U: ?Sized;
}
impl<S, T> X<(T,)> for (S,) {
    type U = str;
}
fn main() {}
