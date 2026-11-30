// (#464 review) a bool's parse with no ParseBoolError written, explicit and inferred; a str's get with an inclusive end
// of usize::MAX (out of bounds: None); a raw module name that is no keyword, written plain too
mod r#foo {
    pub fn f() -> i32 { 1 }
}
fn main() {
    let b: bool = "true".parse().unwrap();
    let c = "false".parse::<bool>().unwrap();
    println!("{} {} {}", b, c, "x".parse::<bool>().is_err());
    println!("{:?} {:?} {:?}", "abc".get(..=usize::MAX), "abc".get(..=1), "abc".get(1..=usize::MAX));
    println!("{}", foo::f() + r#foo::f());
}
