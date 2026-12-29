// The message of an `expect` of a None in a constant.
const A: u8 = 200u8.checked_add(100).expect("too large for a byte");
fn main() { println!("{A}"); }
