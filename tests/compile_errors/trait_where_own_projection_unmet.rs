trait Marker {}
struct Yes;
struct No;
impl Marker for Yes {}
// (the trait's where clause on its own associated type, by the impl its argument chooses)
trait X<T: X<T>>
where
    <T as X<T>>::U: Marker,
{
    type U;
}
impl<S> X<u8> for S {
    type U = Yes;
}
impl<S, T> X<Vec<T>> for S {
    type U = No;
}
fn main() {}
