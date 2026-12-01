// `use crate::io::{Error, ErrorKind, Read};` where the crate root has `use std::{error, io};` (flate2's gz): std's io
// through the crate root's import
use std::{error, io};
mod gz {
    use crate::io::{Error, ErrorKind, Read, Result};
    pub fn bad_header() -> Error {
        Error::new(ErrorKind::InvalidInput, "invalid gzip header")
    }
    pub fn first<R: Read>(mut r: R) -> Result<u8> {
        let mut b = [0u8; 1];
        let n = r.read(&mut b)?;
        if n == 0 {
            return Err(Error::new(ErrorKind::UnexpectedEof, "empty"));
        }
        Ok(b[0])
    }
}
fn no_source(e: &dyn error::Error) -> bool {
    e.source().is_none()
}
fn main() {
    let e = gz::bad_header();
    println!("{} {:?} {}", e, e.kind(), no_source(&e));
    println!("{:?}", gz::first(std::io::Cursor::new(vec![b'x'])).unwrap());
    let _ = io::stdout();
}
