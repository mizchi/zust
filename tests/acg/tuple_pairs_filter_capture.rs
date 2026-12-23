trait HasPairs<I> {
    fn get(i: &mut I) -> Option<Self>
    where
        Self: Sized;
}
impl<I, A> HasPairs<I> for (A, A)
where
    I: Iterator<Item = A> + Clone,
    I::Item: Clone,
{
    fn get(i: &mut I) -> Option<Self> {
        Some((i.next()?, i.next()?))
    }
}
struct Pairs<I, T> {
    it: I,
    marker: Option<T>,
}
impl<I: Iterator, T: HasPairs<I>> Iterator for Pairs<I, T> {
    type Item = T;
    fn next(&mut self) -> Option<T> {
        T::get(&mut self.it)
    }
}
trait Ext: Iterator {
    fn pairs<T: HasPairs<Self>>(self) -> Pairs<Self, T>
    where
        Self: Sized,
    {
        Pairs {
            it: self,
            marker: None,
        }
    }
}
impl<I: Iterator> Ext for I {}
fn main() {
    let threshold = 0u8;
    let xs = [1u8, 2, 3, 4];
    for ((a, b), (c, d)) in xs
        .iter()
        .zip(xs.iter())
        .filter(|(x, _)| **x > threshold)
        .pairs()
    {
        println!("{} {} {} {}", a, b, c, d);
    }
}
