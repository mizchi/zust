// (#464 review, round 5) a line comment between `mod` and a raw name; a slice's get to `..=usize::MAX` (a range value
// too); bool's FromStr by `FromStr::from_str`; splitn with a `)` in a literal of its count, raw strings too
use std::str::FromStr;
mod // a comment
r#ref {
    pub fn f() -> i32 { 5 }
}
fn main() {
    println!("{}", r#ref::f());
    let a = [1u8, 2, 3];
    let r = 0..=usize::MAX;
    println!("{:?} {:?} {:?}", a.get(..=usize::MAX), a.get(r), a.get(..=1));
    let b: bool = FromStr::from_str("true").unwrap();
    println!("{}", b);
    let v: Vec<&str> = "a,b,c".splitn(")".len() + 1, |c: char| c == ',').collect();
    println!("{:?}", v);
    // (a raw string's quote does not end the literal for the scan)
    let w: Vec<&str> = "a,b,c".splitn(r#"" )"#.len() - 2, |c: char| c == ',').collect();
    println!("{:?}", w);
}
