#![allow(deprecated, invalid_from_utf8)]
use std::error::Error;
use std::fmt;

#[derive(Debug)]
struct Named<'a>(&'a str);

impl fmt::Display for Named<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.0)
    }
}

impl Error for Named<'_> {
    fn description(&self) -> &str {
        self.0
    }
}

fn main() {
    let bytes = [255u8];
    let utf8 = std::str::from_utf8(&bytes).unwrap_err();
    println!("{}", Error::description(&utf8));
    let name = String::from("custom");
    println!("{}", Error::description(&Named(&name)));
}
