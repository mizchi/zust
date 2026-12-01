// `r.read_exact(..)` in a generic body with `R = &[u8]`: Read's default of `impl Read for &[u8]`, whose `self.read(..)` has
// `self: &mut &[u8]`
use std::io::{Read, Result};
fn first<R: Read>(mut r: R) -> Result<u8> {
    let mut b = [0u8; 1];
    r.read_exact(&mut b)?;
    Ok(b[0])
}
fn main() {
    println!("{:?}", first(&b"xy"[..]).unwrap());
    let data: &[u8] = b"zz";
    println!("{:?}", first(data).unwrap());
}
