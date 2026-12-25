// A re-export through the crate root's alias of a std module: borsh's `use std::io as io_impl;` in the root and
// `pub mod io { pub use super::io_impl::{Error, ErrorKind, Read, Result}; }`, which its other modules import as
// `use crate::io::{..}`; and the root's own `self::io_impl::..` path.
use std::io as io_impl;

pub mod io {
    pub use super::io_impl::{Error, ErrorKind, Read, Result};
}

mod de {
    use crate::io::{Error, ErrorKind, Read, Result};

    fn unexpected_length(e: Error) -> Error {
        if e.kind() == ErrorKind::UnexpectedEof {
            Error::new(ErrorKind::InvalidData, "unexpected length of input")
        } else {
            e
        }
    }

    pub fn first<R: Read>(reader: &mut R) -> Result<u8> {
        let mut b = [0u8; 1];
        reader.read_exact(&mut b).map_err(unexpected_length)?;
        Ok(b[0])
    }

    pub fn other() -> crate::io::Error {
        crate::io::Error::other("other")
    }
}

fn kind(e: &self::io_impl::Error) -> self::io_impl::ErrorKind {
    e.kind()
}

fn main() {
    let mut full: &[u8] = &[7, 8];
    println!("{:?}", de::first(&mut full).ok());
    let mut empty: &[u8] = &[];
    let e = de::first(&mut empty).unwrap_err();
    println!("{} {:?}", e, kind(&e));
    println!("{}", de::other());
}
