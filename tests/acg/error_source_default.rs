// #197: std::error::Error's default source() (None) for a program's impl and for std's fmt::Error, an impl's own
// source(), and a call through a `&dyn Error` or a trait imported by another name
use std::error::Error;
use std::fmt;
#[derive(Debug)]
struct A;
impl fmt::Display for A { fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result { f.write_str("a") } }
impl Error for A {}
#[derive(Debug)]
struct B(A);
impl fmt::Display for B { fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result { f.write_str("b") } }
impl Error for B { fn source(&self) -> Option<&(dyn Error + 'static)> { Some(&self.0) } }
fn main() {
    use std::error::Error as StdError;
    println!("{}", StdError::source(&fmt::Error).is_none());
    let b = B(A);
    println!("{} {}", b.source().is_some(), A.source().is_none());
    let d: &dyn Error = &b;
    println!("{:?}", d.source().is_some());
    let e = fmt::Error;
    println!("{}", e.source().is_none());
}
