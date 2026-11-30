use std::error::Error;
use std::fmt;
#[derive(Debug)]
struct E;
impl fmt::Display for E { fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result { write!(f, "e") } }
impl Error for E {
    fn source(&self) -> Option<&(dyn Error + 'static)> { None }
    #[allow(deprecated)]
    fn description(&self) -> &str { "desc" }
}
#[allow(deprecated)]
fn main() {
    let e = E;
    println!("{} {}", e.description(), e.source().is_none());
    let s = std::str::from_utf8(&[0xffu8]).unwrap_err();
    println!("{}", s.description());
    println!("{}", s.source().is_none());
    let x: &dyn Error = &e;
    println!("{} {}", x.description(), x.cause().is_none());
}
