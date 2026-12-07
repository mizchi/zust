trait Marker {}
trait Has<T> { type Item; }
struct Item;
struct Good;
struct Bad;
impl Marker for Good {}
impl Has<u8> for Bad { type Item = Item; }
impl Has<u32> for Bad { type Item = Good; }
struct Wrap<T>(T);
impl<T: Has<u8, Item: Marker>> Wrap<T> {
    fn marker(&self) -> u8 { 1 }
}
fn main() { println!("{}", Wrap(Bad).marker()); }
