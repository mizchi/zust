use std::io::{self, Read};
trait ReadExt<T>: Read {
    fn read_be(&mut self) -> io::Result<T>;
}
impl<W: Read + ?Sized> ReadExt<u8> for W {
    fn read_be(&mut self) -> io::Result<u8> {
        Ok(0)
    }
}
impl<W: Read + ?Sized> ReadExt<u32> for W {
    fn read_be(&mut self) -> io::Result<u32> {
        Ok(42)
    }
}
struct Header {
    current: Option<u32>,
    bytes: Vec<u8>,
}
impl Header {
    fn next(&mut self) -> io::Result<()> {
        let mut buf = &self.bytes[..];
        let next = buf.read_be()?;
        self.current = Some(if let Some(seq) = self.current {
            if next != seq + 1 {
                return Ok(());
            }
            next
        } else {
            if next != 0 {
                return Ok(());
            }
            0
        });
        Ok(())
    }
}
fn main() {
    let mut h = Header {
        current: Some(41),
        bytes: vec![],
    };
    h.next().unwrap();
    println!("{}", h.current.unwrap());
}
