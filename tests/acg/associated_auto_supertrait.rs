trait Producer: Send + Sized { type Item; }
struct Wrapped<T: Producer>(T, T::Item);
impl<T: Producer<Item: Send>> Producer for Wrapped<T> {
    type Item = T::Item;
}
struct A;
impl Producer for A { type Item = u32; }
fn main() {
    println!("{}", Wrapped(A, 4).1);
}
