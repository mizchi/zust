// A `&mut Formatter` given for `W: fmt::Write` (regex-syntax's printer, `Writer { wtr: f }`): std's
// `impl Write for Formatter` and `impl<W: Write + ?Sized> Write for &mut W`
use std::fmt;
struct Writer<W> { wtr: W }
impl<W: fmt::Write> Writer<W> {
    fn put(&mut self, s: &str) -> fmt::Result { self.wtr.write_str(s)?; self.wtr.write_char('!') }
}
fn emit<W: fmt::Write>(mut w: W, n: u32) -> fmt::Result { write!(w, "<{}>", n) }
struct S(u32);
impl fmt::Display for S {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        emit(&mut *f, self.0)?;
        let mut w = Writer { wtr: f };
        w.put("x")
    }
}
fn main() {
    let mut s = String::new();
    emit(&mut s, 7).unwrap();
    println!("{} {}", s, S(3));
}
