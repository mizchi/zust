// A module-local `macro_rules!` with a standard macro's name (rustc-demangle 0.1's `macro_rules! write` in
// `mod v0`) shadows the standard one only in its textual scope: inside the module, after a `#[macro_use] mod`, and
// after a definition at the root; `write!` elsewhere is still `core::write!`
#![allow(unused_macros)]
use std::fmt::Write as _;
mod m {
    macro_rules! format {
        ($($t:tt)*) => { String::from("local") };
    }
    pub fn inside() -> String { format!("{}", 1) }
}
#[macro_use]
mod n {
    macro_rules! vec {
        ($($t:tt)*) => { 7usize };
    }
}
fn before() -> String { format!("{}", 2) }
macro_rules! format {
    ($($t:tt)*) => { String::from("root") };
}
fn after() -> String { format!("{}", 3) }
fn main() {
    let mut s = String::new();
    write!(s, "{}", 4).unwrap();
    let v: usize = vec![1, 2];
    println!("{} {} {} {} {}", m::inside(), before(), after(), s, v);
}
