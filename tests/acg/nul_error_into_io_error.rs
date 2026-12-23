// `?` on `CString::new(..)` in a fn returning `io::Result`: std's `From<NulError> for io::Error` (filetime 0.2.30)
use std::ffi::CString;
use std::io;

fn len(s: &str) -> io::Result<usize> {
    let c = CString::new(s)?;
    Ok(c.as_bytes().len())
}

fn main() {
    println!("{}", len("ab").unwrap());
    let e = len("a\0b").unwrap_err();
    println!("{:?} | {} | {:?}", e, e, e.kind());
    let e: io::Error = CString::new("x\0").unwrap_err().into();
    println!("{}", e);
}
