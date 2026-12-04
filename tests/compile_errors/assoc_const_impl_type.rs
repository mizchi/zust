trait Values<T> {
    const VALUE: T;
}
struct Item;
impl Values<u32> for Item {
    const VALUE: u64 = 2;
}
fn main() {}
