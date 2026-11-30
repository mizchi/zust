// either's `read_write` test: an Either of stdin / a byte slice read through Read, of stdout / a mutable byte slice
// written through Write (std's impls for `&[u8]`, `&mut [u8]`, Stdin and Stdout)
use std::error::Error;
use std::fmt;
use std::io::{self, Read, Write};

#[derive(Debug)]
enum Either<L, R> {
    Left(L),
    Right(R),
}
use Either::{Left, Right};

macro_rules! for_both {
    ($value:expr, $pattern:pat => $result:expr) => {
        match $value {
            Either::Left($pattern) => $result,
            Either::Right($pattern) => $result,
        }
    };
}

impl<L: Read, R: Read> Read for Either<L, R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        for_both!(self, inner => inner.read(buf))
    }
}

impl<L: Write, R: Write> Write for Either<L, R> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        for_both!(self, inner => inner.write(buf))
    }
    fn flush(&mut self) -> io::Result<()> {
        for_both!(self, inner => inner.flush())
    }
}

impl<L: fmt::Display, R: fmt::Display> fmt::Display for Either<L, R> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for_both!(self, inner => inner.fmt(f))
    }
}

impl<L: Error, R: Error> Error for Either<L, R> {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        for_both!(self, inner => inner.source())
    }
    #[allow(deprecated)]
    fn description(&self) -> &str {
        for_both!(self, inner => inner.description())
    }
    #[allow(deprecated)]
    fn cause(&self) -> Option<&dyn Error> {
        for_both!(self, inner => inner.cause())
    }
}

#[allow(deprecated)]
fn main() {
    let use_stdio = false;
    let mockdata = [0xff; 256];

    let mut reader = if use_stdio { Left(io::stdin()) } else { Right(&mockdata[..]) };

    let mut buf = [0u8; 16];
    assert_eq!(reader.read(&mut buf).unwrap(), buf.len());
    assert_eq!(&buf, &mockdata[..buf.len()]);

    let mut mockbuf = [0u8; 256];
    let mut writer = if use_stdio { Left(io::stdout()) } else { Right(&mut mockbuf[..]) };

    let buf = [1u8; 16];
    assert_eq!(writer.write(&buf).unwrap(), buf.len());
    writer.flush().unwrap();
    drop(writer);
    println!("{:?}", &mockbuf[14..18]);

    // writing past the slice's end writes what fits
    let mut small = [0u8; 4];
    let mut w = &mut small[..];
    println!("{} {} {}", w.write(&[7u8; 3]).unwrap(), w.write(&[8u8; 3]).unwrap(), w.write(&[9u8]).unwrap());
    println!("{:?}", small);

    // stdout as a Write, through an Either too
    let mut out: Either<io::Stdout, &mut [u8]> = Left(io::stdout());
    out.write_all(b"to stdout\n").unwrap();
    out.flush().unwrap();

    // an Error's deprecated defaults, through an Either of two std errors
    let e: Either<std::str::Utf8Error, std::num::ParseIntError> = Left(std::str::from_utf8(&[0xffu8]).unwrap_err());
    println!("{} | {} | {}", e, e.description(), e.source().is_none() && e.cause().is_none());
}
