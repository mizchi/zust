// (#829 review) a std rename (`use std::fmt::Write`) leaves an enum's variant of the name and a path through a module
// with a comment before the name (`a :: /* c */ Write`) alone
use std::fmt::Write;
mod a { pub struct Write; }
#[derive(Debug)]
enum Op<T> where T: Copy {
    #[allow(dead_code)]
    Read(u8, T, [u8; 2]),
    #[allow(dead_code)] Write,
    Both { w: u8 },
}
#[derive(Debug)]
enum Plain { Write = 3, Other }
struct Holder<W: Write>(W);
enum Carry<W: Write> { One(u8, W, u8), Two { w: W } }
fn take(w: &mut impl Write, o: Plain) {
    write!(w, "{:?}/{}", o, Plain::Write as u8).unwrap();
}
fn main() {
    let mut s = String::new();
    write!(s, "{:?} {:?} ", Op::<u8>::Write, Op::Read(1, 2u8, [3, 4])).unwrap();
    take(&mut s, Plain::Other);
    let h = Holder(String::new());
    let c: Carry<String> = Carry::One(1, String::from("x"), 2);
    let _ = a::Write;
    let _ = a :: /* c */ Write;
    if let Carry::One(_, mut w, _) = c { w.write_str("y").unwrap(); s.push_str(&w); }
    if let Carry::Two { w } = (Carry::Two { w: h.0 }) { s.push_str(&w); }
    println!("{s}");
}
