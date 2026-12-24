use std::fmt;
use std::io::{self, Write};

// A trait for a shared reference must not change the prelude writer.
trait HeaderName { fn as_str(&self) -> &str; }
impl HeaderName for &String { fn as_str(&self) -> &str { "header" } }

struct Fails;
impl Write for Fails {
    fn write(&mut self, _: &[u8]) -> io::Result<usize> {
        Err(io::Error::new(io::ErrorKind::NotConnected, "closed"))
    }
    fn flush(&mut self) -> io::Result<()> { Ok(()) }
}

struct NeverFormatted;
impl fmt::Display for NeverFormatted {
    fn fmt(&self, _: &mut fmt::Formatter) -> fmt::Result {
        panic!("should have stopped on the first writer error")
    }
}

fn main() {
    let error = write!(Fails, "prefix {}", NeverFormatted).unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::NotConnected);
    let word = Box::new("first");
    assert!(word.contains("irs"));
    let mut bytes = Vec::<u8>::new();
    write!(bytes, "{} + {} = {}", 17, 25, 42).unwrap();
    println!("{}", String::from_utf8(bytes).unwrap());
}
