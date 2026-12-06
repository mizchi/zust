use std::fmt::{self, Debug, Formatter};
#[derive(Debug)]
struct Value(u32);
struct Wrapper(Value);
impl Debug for Wrapper {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> fmt::Result {
        <Value as fmt::Debug>::fmt(&self.0, formatter)
    }
}
fn main() {
    println!("{:?}", Wrapper(Value(31)));
}
