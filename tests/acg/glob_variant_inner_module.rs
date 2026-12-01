// A module declared in a block with a glob of an enum whose variant another enum shares: the module sees none of the
// block's imports, its names are its own (#479 review)
#[allow(dead_code)]
#[derive(Clone, Copy)]
enum A { X = 1 }
#[allow(dead_code)]
#[derive(Clone, Copy)]
enum B { X = 2 }
fn main() {
    use A::*;
    mod inner {
        pub const X: u8 = 7;
        pub fn f() -> u8 { X }
    }
    println!("{} {}", inner::f(), X as u8);
}
