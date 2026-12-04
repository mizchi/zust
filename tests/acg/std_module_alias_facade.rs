// A crate's own module that re-exports std's under another name: `use std::io as imp;` with `pub use self::imp::{..}`
// (serde_json's io facade), and a trait impl for the type it names
mod io {
    pub use self::imp::{Error, ErrorKind, Result, Write};
    use std::io as imp;
    pub use std::io::{Bytes, Read};
}
mod error {
    use crate::io;
    use core::fmt::{self, Debug, Display};
    use std::error;
    use std::io::ErrorKind;

    pub struct Error {
        pub code: u8,
    }
    impl Debug for Error {
        fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
            write!(f, "Error({})", self.code)
        }
    }
    impl Display for Error {
        fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
            write!(f, "error {}", self.code)
        }
    }
    impl error::Error for Error {}
    impl From<Error> for io::Error {
        fn from(j: Error) -> Self {
            match j.code {
                0 => io::Error::new(ErrorKind::InvalidData, j),
                _ => io::Error::new(ErrorKind::UnexpectedEof, j),
            }
        }
    }
}
mod shadow {
    use std::io as imp;
    enum Choice { Error }

    pub fn probe() -> bool {
        use self::Choice as imp;
        use imp::Error;
        use self::imp::Error as IoError;
        let _: Option<IoError> = None;
        let _: Choice = Error;
        true
    }
}

fn main() {
    let e: std::io::Error = error::Error { code: 0 }.into();
    println!("{} {:?}", e, e.kind());
    let e: io::Error = error::Error { code: 4 }.into();
    println!("{} {:?}", e, e.kind());
    let r: io::Result<u8> = Err(e);
    println!("{}", r.is_err());
    println!("{}", shadow::probe());
}
