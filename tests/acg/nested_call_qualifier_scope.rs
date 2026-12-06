trait Getter<T>: Sized {
    fn get(self, input: T) -> T { input }
}
struct Inner;
impl Getter<u16> for Inner {}

trait Tag<T> {
    fn add(value: u16, tag: T) -> (u16, T) { (value + 1, tag) }
}
struct Outer;
impl Tag<u8> for Outer {}

fn main() {
    let result = <Outer as Tag<u8>>::add(Inner.get(300), 7);
    println!("{} {}", result.0, result.1);
}
