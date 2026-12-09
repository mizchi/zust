//! A closure whose result error another arm gives (`Err(Error)`), with a `?` on another error type (`Other`): the
//! `?` converts by `From<Other> for Error`, which does not hold. The result's error is not taken from the `?`.
//@ rule: type checking
//@ expect: reject
#[derive(Debug)]
struct Error;
#[derive(Debug)]
struct Other;
fn f(n: u8) -> Result<u8, Other> {
    if n > 0 { Ok(n) } else { Err(Other) }
}
fn main() {
    let g = |n: u8| match n {
        1 => Ok(f(n)?), //~ ERROR
        _ => Err(Error),
    };
    println!("{:?}", g(1));
}
