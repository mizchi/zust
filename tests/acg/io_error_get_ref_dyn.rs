// `io::Error::get_ref`: the error `io::Error::new` was given, as a `dyn Error`, in a program that names the object type.
use std::error::Error;
use std::fmt;
use std::io;

#[derive(Debug)]
struct Mine(u8);
impl fmt::Display for Mine {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "mine {}", self.0)
    }
}
impl Error for Mine {}

fn show(e: &io::Error) {
    let inner: Option<&(dyn Error + Send + Sync + 'static)> = e.get_ref();
    match inner {
        Some(i) => println!("{} / {} / {:?}", e, i, i),
        None => println!("{} / none", e),
    }
}

fn main() {
    show(&io::Error::new(io::ErrorKind::InvalidData, "text"));
    show(&io::Error::new(io::ErrorKind::Other, Mine(3)));
    show(&io::Error::new(io::ErrorKind::Other, String::from("owned")));
    show(&io::Error::from(io::ErrorKind::UnexpectedEof));
    show(&io::Error::from_raw_os_error(13));
    let e = io::Error::new(io::ErrorKind::Other, "x");
    if let Some(i) = e.get_ref() {
        println!("{} {}", i.to_string(), i.source().is_none());
    }
}
