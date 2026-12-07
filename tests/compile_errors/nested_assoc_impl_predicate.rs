trait Marker {}
trait Inner { type Item; }
trait Outer { type Member: Inner; }
struct Wrap<T>(T);
struct Bad;
struct Item;
impl Inner for Bad { type Item = Item; }
impl Outer for Bad { type Member = Bad; }
impl<T: Outer<Member: Inner<Item: Marker>>> Wrap<T> {
    fn marker(&self) -> u8 { 1 }
}
fn main() { println!("{}", Wrap(Bad).marker()); }
