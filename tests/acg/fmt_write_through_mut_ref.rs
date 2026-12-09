// std's `impl<W: fmt::Write + ?Sized> fmt::Write for &mut W`: a `&mut String` given for `impl fmt::Write` / `W: Write`
// (tracing-subscriber's `Writer::new(&mut buf)` of a `buf: &mut String`)
use std::fmt::{self, Write};
pub struct Writer<'w> { writer: &'w mut dyn fmt::Write }
impl<'w> Writer<'w> {
    pub fn new(writer: &'w mut impl fmt::Write) -> Self { Writer { writer: writer as &mut dyn fmt::Write } }
}
impl fmt::Write for Writer<'_> {
    fn write_str(&mut self, s: &str) -> fmt::Result { self.writer.write_str(s) }
}
fn put<W: Write>(mut w: W, n: u32) -> fmt::Result { write!(w, "<{n}>")?; w.write_char('!') }
fn main() {
    let mut owned = String::new();
    let mut a;
    let buf: &mut String = if owned.is_empty() { a = &mut owned; &mut *a } else { unreachable!() };
    let mut w = Writer::new(&mut *buf);
    write!(w, "x{}", 1).unwrap();
    let mut buf2 = &mut *buf;
    write!(Writer::new(&mut buf2), "y").unwrap();
    put(&mut *buf, 7).unwrap();
    let mut s = String::from("s:");
    put(&mut s, 8).unwrap();
    println!("{owned} {s}");
}
