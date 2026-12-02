// `as_ref()` on a text value takes the bound of the parameter it is the value of: `B: AsRef<[u8]>` gives bytes beside
// a `P: AsRef<Path>`, which gives the path (the parameters of different types: the receiver's type tells them apart)
use std::path::Path;
fn first<P: AsRef<Path>, B: AsRef<[u8]>>(p: P, b: B) -> (u8, bool) {
    let bytes = b.as_ref();
    (bytes[0], p.as_ref().is_absolute())
}
fn main() {
    println!("{:?}", first("/a", String::from("xyz")));
    println!("{:?}", first(String::from("rel"), "A"));
}
