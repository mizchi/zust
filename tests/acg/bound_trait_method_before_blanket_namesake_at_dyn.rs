// A method of a trait the parameter's bound names (`R: Read + ByteReader`) before one of the same name of another
// trait in scope that a blanket impl gives it (lzma-rust2's `impl<T: Read> RangeReader for T`): rustc's probe takes the
// bound's, no ambiguity (E0034)
use std::io::{Read, Result};
trait ByteReader {
    fn read_u8(&mut self) -> Result<u8>;
    fn read_u32_be(&mut self) -> Result<u32>;
}
impl<T: Read> ByteReader for T {
    fn read_u8(&mut self) -> Result<u8> {
        let mut b = [0u8; 1];
        self.read_exact(&mut b)?;
        Ok(b[0])
    }
    fn read_u32_be(&mut self) -> Result<u32> {
        let mut b = [0u8; 4];
        self.read_exact(&mut b)?;
        Ok(u32::from_be_bytes(b))
    }
}
trait RangeReader {
    fn read_u8(&mut self) -> u8;
}
impl<T: Read> RangeReader for T {
    fn read_u8(&mut self) -> u8 {
        let mut b = [0u8; 1];
        match self.read_exact(&mut b) { Ok(()) => b[0], Err(_) => 1 }
    }
}
fn byte<R: Read>(mut r: R) -> u8 { RangeReader::read_u8(&mut r) }
fn prepare<R: Read + ByteReader>(mut reader: R) -> Result<(u8, u32)> {
    let b = reader.read_u8()?;
    let code = reader.read_u32_be()?;
    Ok((b, code))
}
fn main() {
    let data = [0u8, 1, 2, 3, 4, 5];
    println!("{:?} {}", prepare(&data[..]).unwrap(), byte(&data[2..]));
    let mut boxed: Box<dyn Read> = Box::new(&data[1..]);
    println!("{:?}", prepare(&mut boxed).unwrap());
    let mut slice: &[u8] = &data[..];
    let dynamic: &mut dyn Read = &mut slice;
    println!("{:?}", prepare(dynamic).unwrap());
}
