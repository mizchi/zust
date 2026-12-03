// chacha20 0.10 (rand's StdRng): a format string made by concat! / stringify! in a macro, and concat! with a
// nested stringify!
use std::fmt;
struct R;
macro_rules! imp { ($R:ident) => { impl fmt::Debug for $R { fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result { write!(f, concat!(stringify!($R), " {{ ... }}")) } } }; }
imp!(R);
macro_rules! literal { () => { "some" }; }
macro_rules! nested_literal { () => { literal!() }; }
fn main() {
    assert_eq!(concat!(nested_literal!(), "thing"), "something");
    assert!(matches!("255;1.20;-16", concat!(0xffu8, ";", 1.20f32, ";", -0x10i32)));
    println!("{:?}", R);
    println!(concat!("a", "-{}"), 1);
    let s = format!(concat!(stringify!(xy), "={}"), 2);
    println!("{s}");
}
