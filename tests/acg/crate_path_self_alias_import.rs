mod m {
    use std::io::{self as sio, Read};
    use std::/*xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxé*/fmt;
    pub fn f() -> Result<usize, crate::m::sio::Error> {
        let mut b = [0u8; 2];
        let n = (&[1u8, 2, 3][..]).read(&mut b)?;
        let _ = fmt::Error;
        Ok(n)
    }
}
use std::io::{self as sio};
fn g() -> crate::sio::ErrorKind { crate::sio::ErrorKind::Other }
fn main() {
    println!("{:?} {:?}", m::f().unwrap(), g());
}
