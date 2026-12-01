// #314: a program's own `struct Error` beside `io::Error` written after a type ascription (`let e: io::Error`,
// `fn f(e: io::Error)`): the path from `use std::io` is std's, not renamed as the program's Error is
use std::{fmt, io};

#[derive(Debug)]
struct Error;

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str("invalid HTTP date")
    }
}

impl std::error::Error for Error {}

impl From<Error> for io::Error {
    fn from(e: Error) -> io::Error {
        io::Error::new(io::ErrorKind::Other, e)
    }
}

fn kind_of(e: io::Error) -> io::ErrorKind {
    e.kind()
}

fn main() {
    let e: io::Error = Error.into();
    println!("{} {:?}", e, e.kind());
    let m = io::Error::new(io::ErrorKind::InvalidData, "bad header");
    println!("{} {:?}", m, m.kind());
    let f: io::Error = From::from(Error);
    println!("{:?}", kind_of(f));
}
