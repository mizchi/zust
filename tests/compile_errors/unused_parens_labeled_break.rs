#![deny(unused_parens)]
fn main() {
    let _: i32 = 'outer: loop { let _ = (break 'outer 1); };
}
