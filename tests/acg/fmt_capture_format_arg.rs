// A format string's capture of a const renamed for a module collision is renamed; other string arguments are text,
// `println!("{}", "{X}")`, as are a string of another macro, `concat!("{X}")`. A block's import of the name is the
// one the capture names
mod a {
    pub const X: u8 = 1;
    pub fn show() -> String {
        format!("{X} {}", "{X}")
    }
    pub fn imported() -> String {
        use crate::b::X;
        format!("{X}")
    }
    pub fn asserted() {
        assert_eq!(X, 1, "{X} {}", "{X}");
        assert!(X == 1, "{X}");
    }
}
mod b {
    pub const X: u8 = 2;
    pub fn show() -> String {
        let s = concat!("{X}", "!");
        let mut out = String::new();
        use std::fmt::Write;
        write!(out, "{X} {s} {}", "{X}").unwrap();
        out
    }
}
fn main() {
    println!("{}", a::show());
    println!("{}", b::show());
    println!("{}", a::imported());
    a::asserted();
}
