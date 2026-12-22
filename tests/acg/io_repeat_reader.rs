// `io::repeat(byte)`: a reader of that byte without end, read through `take` (zip's stale-footer fill).
use std::io::{self, Read};
fn main() {
    let (a, b): (u64, u64) = (3, 8);
    let mut out = Vec::new();
    io::copy(&mut io::repeat(0xFF).take(b - a), &mut out).unwrap();
    println!("{:?}", out);
    let mut s = Vec::new();
    io::repeat(7).take(2).read_to_end(&mut s).unwrap();
    println!("{:?}", s);
}
