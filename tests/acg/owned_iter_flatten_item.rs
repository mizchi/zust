use std::iter::{Flatten, Map};
trait Other {
    type Item;
}
impl<T> Other for T
where
    T: Iterator,
{
    type Item = i64;
}
struct Values<T> {
    iter: Map<Flatten<std::vec::IntoIter<Vec<u32>>>, fn(u32) -> T>,
}
fn make<T: From<u32>>(n: u32) -> T {
    T::from(n)
}
fn values<T: From<u32>>(items: Vec<Vec<u32>>) -> Values<T> {
    let iter = items.into_iter().flatten();
    Values {
        iter: iter.map(make),
    }
}
fn main() {
    let mut v = values::<u64>(vec![vec![], vec![42]]);
    println!("{:?} {:?}", v.iter.next(), v.iter.next());
}
