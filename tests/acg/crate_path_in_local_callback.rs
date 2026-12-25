pub struct Tag(pub u32);
macro_rules! describe {
    ($callback:ident) => { $callback! { $crate::Tag } };
}
macro_rules! handler {
    ($ty:ty) => { pub fn run(value: $ty) -> u32 { value.0 } };
}
describe!(handler);
fn main() { println!("{}", run(Tag(42))); }
