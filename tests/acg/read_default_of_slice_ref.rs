// `r.read_exact(..)` in a generic body with `R = &[u8]`: Read's default of `impl Read for &[u8]`, whose `self.read(..)` has
// `self: &mut &[u8]`
use std::io::{Read, Result};
fn first<R: Read>(mut r: R) -> Result<u8> {
    let mut b = [0u8; 1];
    r.read_exact(&mut b)?;
    Ok(b[0])
}
fn next_index(index: &mut usize) -> usize {
    let current = *index;
    *index += 1;
    current
}
trait ByteTag { fn tag(&self) -> u8 { 11 } }
trait WordTag { fn tag(&self) -> u8 { 22 } }
impl ByteTag for &[u8] {}
impl WordTag for &[u32] {}
fn main() {
    let bytes: &[u8] = &[1];
    let words: &[u32] = &[2];
    println!("{} {}", bytes.tag(), words.tag());
    let mut readers = [&b"ab"[..], &b"XY"[..]];
    let mut index = 0;
    let first_byte = readers[next_index(&mut index)].bytes().next().unwrap().unwrap();
    println!("{} {}", first_byte, index);
    index = 0;
    let mut byte = [0u8; 1];
    readers[next_index(&mut index)].read_exact(&mut byte).unwrap();
    println!("{} {} {}", index, byte[0], readers[0][0]);
    println!("{:?}", first(&b"xy"[..]).unwrap());
    let data: &[u8] = b"zz";
    println!("{:?}", first(data).unwrap());
}
