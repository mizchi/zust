// #504 review, round 5: std's CharTryFromError is an Error
use std::error::Error;
fn accept<E: Error>(e: E) -> String { e.to_string() }
fn main() {
    println!("{}", accept(char::try_from(0xD800u32).unwrap_err()));
    let e = char::try_from(0x110000u32).unwrap_err();
    let d: &dyn Error = &e;
    println!("{}", d.source().is_none());
}
