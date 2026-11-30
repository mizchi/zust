// #478 review: Cow<str>s equal by their text, an Owned and a Borrowed one alike (two from_utf8_lossy results)
use std::borrow::Cow;
fn main() { let a = String::from_utf8_lossy(b"\xff"); let b = String::from_utf8_lossy("\u{FFFD}".as_bytes()); let c: Cow<str> = Cow::Borrowed("x"); let d: Cow<str> = Cow::Owned("x".to_string()); println!("{} {} {}", a == b, c == d, a == c); }
