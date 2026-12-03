// A char into an integer by `try_into` / `u8::try_from(c)`: its code point when it fits (regex-syntax's
// `u8::try_from(self.c).ok()`), and `char::try_from(b)` of a u8
use std::convert::{Infallible, TryFrom, TryInto};
use std::str::FromStr;
fn main() {
    let c = 'A';
    let b: Result<u8, _> = c.try_into();
    println!("{:?} {:?} {:?}", b.ok(), u8::try_from('é').ok(), u8::try_from('日').is_err());
    let w: u16 = '日'.try_into().unwrap();
    let x: u32 = u32::from('\u{10FFFF}');
    println!("{} {}", w, x);
    let parsed = <u8 as FromStr>::from_str("65").unwrap();
    let decoded: Result<char, Infallible> = char::try_from(parsed);
    println!("{}", decoded.unwrap());
    let mut buf = [0u8; 4];
    let s = 'é'.encode_utf8(&mut buf);
    println!("{} {}", s, s.len());
    println!("{:?}", 'x'.encode_utf8(&mut [0; 4]).to_string().into_bytes());
}
