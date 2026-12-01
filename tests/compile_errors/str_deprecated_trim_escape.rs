#![allow(deprecated)]
fn bad<'a>() -> &'a str {
    let s = String::from("  example");
    s.trim_left()
}
fn main() { let _ = bad(); }
