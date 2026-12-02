// `?` converts an ErrorKind into io::Error through From; errors of a kind alone made in a loop share their payload
use std::io::{Error, ErrorKind};
fn f() -> std::io::Result<()> {
    let r: Result<(), ErrorKind> = Err(ErrorKind::Other);
    r?;
    Ok(())
}
fn main() {
    let e = f().unwrap_err();
    println!("{} {:?}", e, e.kind());
    let mut n = 0;
    for i in 0..10000 {
        let e = Error::from(if i % 2 == 0 { ErrorKind::WouldBlock } else { ErrorKind::Interrupted });
        if e.kind() == ErrorKind::Interrupted {
            n += 1;
        }
    }
    let a: Error = ErrorKind::NotFound.into();
    println!("{} {} {:?} {}", n, a, a.kind(), Error::from(ErrorKind::WouldBlock));
}
