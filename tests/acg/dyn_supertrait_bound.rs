// A trait object meets a bound of its trait's supertrait: `&dyn Error` is Display (tokio's `is_rt_shutdown_err`
// compares an io::Error's `get_ref()` by its text through `impl Display`)
use std::error::Error;
use std::fmt::{self, Display, Write};
use std::io;
fn show(d: impl Display) -> String { format!("{d}") }
fn show2<T: Display + ?Sized>(d: &T) -> String { format!("[{d}]") }
#[derive(Debug)] struct Mine;
impl Display for Mine { fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result { f.write_str("mine") } }
impl Error for Mine {}
fn display_eq(d: impl Display, s: &str) -> bool {
    struct Eq<'r> { rest: &'r str, unequal: bool }
    impl Write for Eq<'_> {
        fn write_str(&mut self, s: &str) -> fmt::Result {
            match self.rest.strip_prefix(s) { Some(r) if !self.unequal => self.rest = r, _ => self.unequal = true }
            Ok(())
        }
    }
    let mut e = Eq { rest: s, unequal: false };
    let _ = write!(e, "{d}");
    e.rest.is_empty() && !e.unequal
}
fn shutdown(err: &io::Error) -> bool {
    match err.get_ref() {
        Some(inner) => err.kind() == io::ErrorKind::Other && inner.source().is_none() && display_eq(inner, "down"),
        None => false,
    }
}
fn main() {
    let e = io::Error::new(io::ErrorKind::Other, "down");
    let r = e.get_ref().unwrap();
    println!("{} {}", r, show2(r));
    let m: &dyn Error = &Mine;
    let s: &(dyn Error + Send + Sync) = &Mine;
    println!("{} {} {}", show(m), show(s), show(r));
    let up = io::Error::new(io::ErrorKind::Other, "up");
    println!("{} {} {}", shutdown(&e), shutdown(&up), shutdown(&io::Error::from(io::ErrorKind::NotFound)));
}
