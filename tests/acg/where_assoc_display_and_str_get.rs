// `where N::Err: Display` holds of the associated type (syn's base10_parse), and `s.get(1..)?` of a str is an
// `Option<&str>` to inference too
use std::fmt::Display;
use std::str::FromStr;
pub fn parse_num<N>(s: &str) -> Result<N, String>
where
    N: FromStr,
    N::Err: Display,
{
    s.parse().map_err(|err: N::Err| format!("bad: {}", err))
}
fn tail(s: &str) -> Option<u32> {
    let mut n = 0;
    for b in s.get(1..)?.bytes() {
        n += b as u32;
    }
    Some(n)
}
fn main() {
    let a: Result<u8, String> = parse_num("12");
    let b: Result<u8, String> = parse_num("x");
    println!("{:?} {} {:?} {:?}", a, b.is_err(), tail("abc"), tail(""));
}
