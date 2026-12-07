trait Producer: Send + Sized { type Item; }
trait Other { type Item; }
struct Wrapped<T: Producer>(T, T::Item);
impl<T: Producer + Other<Item: Send>> Producer for Wrapped<T> {
    type Item = <T as Producer>::Item;
}
fn main() {}
