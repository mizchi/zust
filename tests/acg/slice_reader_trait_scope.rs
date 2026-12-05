use core::convert::Infallible;

#[derive(Debug)]
enum ReadExactError<E> {
    UnexpectedEof,
    Other(E),
}
impl<E> From<E> for ReadExactError<E> {
    fn from(e: E) -> Self {
        Self::Other(e)
    }
}
trait ErrorType {
    type Error;
}
trait ByteReader: ErrorType {
    fn read(&mut self, buf: &mut [u8]) -> Result<usize, Self::Error>;
    fn read_exact(&mut self, buf: &mut [u8]) -> Result<(), ReadExactError<Self::Error>>;
}
impl ErrorType for &[u8] {
    type Error = Infallible;
}
impl ByteReader for &[u8] {
    fn read(&mut self, buf: &mut [u8]) -> Result<usize, Self::Error> {
        buf[0] = (*self)[0];
        Ok(1)
    }
    fn read_exact(&mut self, buf: &mut [u8]) -> Result<(), ReadExactError<Self::Error>> {
        if self.len() < buf.len() {
            return Err(ReadExactError::UnexpectedEof);
        }
        self.read(buf)?;
        Ok(())
    }
}
fn main() {
    let mut buf = [0u8; 1];
    let mut src: &[u8] = &[5];
    ByteReader::read_exact(&mut src, &mut buf).unwrap();
    println!("{} {}", buf[0], standard::read_byte(&[9]));
}

mod standard {
    use std::io::Read;

    pub fn read_byte(mut input: &[u8]) -> u8 {
        let mut buf = [0u8; 1];
        Read::read_exact(&mut input, &mut buf).unwrap();
        buf[0]
    }
}
