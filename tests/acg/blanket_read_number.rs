use std::io::{Read, Result};
trait ReadNumber<T>: Read {
    fn number(&mut self) -> Result<T>;
}
impl<R: Read + ?Sized> ReadNumber<u8> for R {
    fn number(&mut self) -> Result<u8> {
        let mut b = [0u8; 1];
        self.read_exact(&mut b)?;
        Ok(b[0])
    }
}
impl<R: Read + ?Sized> ReadNumber<u32> for R {
    fn number(&mut self) -> Result<u32> {
        let mut b = [0u8; 4];
        self.read_exact(&mut b)?;
        Ok(u32::from_be_bytes(b))
    }
}
fn both(mut input: &[u8]) -> Result<u32> {
    let first = input.number()?;
    let next: u8 = input.number().unwrap();
    println!("{} {}", next, input.len());
    Ok(first)
}
fn main() {
    println!("{}", both(&[1, 2, 3, 4, 5]).unwrap());
}
