use std::error::Error;
use std::fmt::{self, Display, Formatter};
use std::sync::Arc;

#[derive(Debug)]
struct Inner;
impl Display for Inner {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result { write!(f, "inner") }
}
impl Error for Inner {}

#[derive(Debug)]
struct Outer;
impl Display for Outer {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result { write!(f, "outer") }
}
impl Error for Outer {
    fn source(&self) -> Option<&(dyn Error + 'static)> { Some(&Inner) }
}

fn main() {
    let shared = Arc::new(Outer);
    let error: &dyn Error = &shared;
    println!("{} {}", error, error.source().unwrap());
}
