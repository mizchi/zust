// A `&&'a dyn Display` returned as a `&'a dyn Display`: rustc unsizes the outer reference (the inner one is a
// Display), whose region is the parameter's own anonymous one, so it must outlive 'a (E0621 in rustc). It was taken
// as a deref to the inner `&'a dyn Display` before, and accepted.
use std::fmt::Display;
fn f<'a>(x: &&'a dyn Display) -> &'a dyn Display {
    x
}
fn main() {
    let v = 3u8;
    let d: &dyn Display = &v;
    println!("{}", f(&d));
}
