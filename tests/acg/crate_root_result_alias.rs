// The crate root's own `type Result<T>` beside the prelude's enum (#254: `pub type Result<T> = std::result::Result<T,
// Error>;`, as many crates write it): a use with one argument is the alias, one with two is std's (a module's
// `Result<u8, String>` that does not import the alias), and std's `io::Result<T>` keeps its io::Error
use std::io::{self, Write};

#[derive(Debug)]
pub struct Error(u8);
pub type Result<T> = core::result::Result<T, Error>;

mod m {
    pub fn std_result() -> Result<u8, String> {
        Err("std".to_string())
    }
    pub fn own() -> super::Result<u8> {
        Err(super::Error(2))
    }
}

fn check(x: u8) -> Result<u8> {
    if x > 1 { Ok(x) } else { Err(Error(x)) }
}
fn chain() -> Result<u8> {
    let a = check(5)?;
    Ok(a + 1)
}
fn io_write(w: &mut Vec<u8>) -> io::Result<usize> {
    w.write(b"ab")
}

fn main() {
    let unit: Result<()> = Ok(());
    println!("{:?} {:?} {:?} {:?} {:?}", m::std_result(), m::own(), check(0), chain(), unit);
    let mut buf = vec![];
    println!("{:?} {}", io_write(&mut buf), buf.len());
}
