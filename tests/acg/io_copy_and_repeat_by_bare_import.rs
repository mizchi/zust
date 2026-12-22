// `use std::io::{copy, repeat};`: io's functions by their bare names, not ptr's `copy` (unsafe) nor Iterator's `repeat`.
use std::io::{copy, repeat, sink, Read, Write};
use std::ptr;

fn main() {
    let data = b"hello world";
    let src: &[u8] = &data[..];
    let mut limited = src.take(5);
    let n = copy(&mut limited, &mut sink()).unwrap();
    let mut out = Vec::new();
    let m = copy(&mut repeat(b'z').take(3), &mut out).unwrap();
    out.write_all(b"!").unwrap();
    let a = [1u8, 2, 3];
    let mut b = [0u8; 3];
    unsafe { ptr::copy(a.as_ptr(), b.as_mut_ptr(), 3) };
    let r: Vec<u8> = std::iter::repeat(4u8).take(2).collect();
    println!("{n} {m} {:?} {:?} {:?}", String::from_utf8(out).unwrap(), b, r);
}
