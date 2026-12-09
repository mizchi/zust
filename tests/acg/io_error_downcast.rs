// io::Error::downcast (quick-xml's `From<io::Error>`): the payload of `io::Error::new(kind, e)` where it is the type asked
// for; the error itself otherwise (another payload's type, a message, a kind's or an OS error)
use std::fmt;
use std::io;

#[derive(Debug, PartialEq)]
struct EncodingError(String);
impl fmt::Display for EncodingError {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "encoding: {}", self.0)
    }
}
impl std::error::Error for EncodingError {}

#[derive(Debug)]
struct Other;
impl fmt::Display for Other {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str("other")
    }
}
impl std::error::Error for Other {}

fn classify(e: io::Error) -> String {
    match e.kind() {
        io::ErrorKind::InvalidData => match e.downcast::<EncodingError>() {
            Ok(err) => format!("encoding {:?}", err),
            Err(err) => format!("io {} ({:?})", err, err.kind()),
        },
        _ => format!("plain {}", e),
    }
}

fn main() {
    println!("{}", classify(io::Error::new(io::ErrorKind::InvalidData, EncodingError("bad utf-8".to_string()))));
    println!("{}", classify(io::Error::new(io::ErrorKind::InvalidData, Other)));
    println!("{}", classify(io::Error::new(io::ErrorKind::InvalidData, "a message")));
    println!("{}", classify(io::Error::from(io::ErrorKind::InvalidData)));
    println!("{}", classify(io::Error::new(io::ErrorKind::NotFound, EncodingError("x".to_string()))));
    println!("{}", classify(io::Error::from_raw_os_error(2)));
}
