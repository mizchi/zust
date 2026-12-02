// io::Error::from(ErrorKind): std's Kind(..) error, shown as the kind's description
use std::io::{self, ErrorKind};
fn rd(b: &[u8], n: usize) -> Result<&[u8], io::Error> {
    match b.get(..n) {
        Some(r) => Ok(r),
        None => Err(io::Error::from(ErrorKind::UnexpectedEof)),
    }
}
fn main() {
    let e = rd(b"ab", 3).unwrap_err();
    println!("{e}");
    println!("{e:?}");
    println!("{:?}", e.kind());
    let e2: io::Error = ErrorKind::InvalidData.into();
    println!("{} / {:?} / {}", e2, e2, e2.kind() == ErrorKind::InvalidData);
    let e3 = io::Error::from(ErrorKind::NotFound);
    println!("{e3} {:?}", e3.raw_os_error());
    println!("{:?}", rd(b"abc", 2));
}
