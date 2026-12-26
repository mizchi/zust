// The crate root's `use std::io as io_impl;`, named by a module as `super::io_impl` (borsh's lib.rs: `pub mod io {
// pub use super::io_impl::{Error, ErrorKind, Read, Result, Write}; }`), then imported from it, `use
// crate::io::{Error, ErrorKind, Read, Result};`, and at the root as `self::io_impl` ("cannot find type `Error`" before)
use std::io as io_impl;

pub mod io {
    pub use super::io_impl::{Error, ErrorKind, Read, Result, Write};
}

use self::io_impl::Cursor;

mod de {
    use crate::io::{Error, ErrorKind, Read, Result};

    fn unexpected_eof_to_invalid_data(e: Error) -> Error {
        if e.kind() == ErrorKind::UnexpectedEof {
            Error::new(ErrorKind::InvalidData, "short input")
        } else {
            e
        }
    }

    pub fn read_byte<R: Read>(reader: &mut R) -> Result<u8> {
        let mut b = [0u8; 1];
        reader.read_exact(&mut b).map_err(unexpected_eof_to_invalid_data)?;
        Ok(b[0])
    }
}

fn main() {
    let mut input = Cursor::new(vec![7u8]);
    println!("{:?}", de::read_byte(&mut input).ok());
    println!("{:?}", de::read_byte(&mut input).map_err(|e| e.kind()));
    let mut out = Vec::new();
    io::Write::write_all(&mut out, b"ok").unwrap();
    println!("{}", String::from_utf8(out).unwrap());
}
