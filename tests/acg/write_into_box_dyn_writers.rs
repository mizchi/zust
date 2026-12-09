// write! into trait objects in a Box: a Box<dyn io::Write>, a &mut Box<dyn io::Write>, a Box<dyn fmt::Write>, a
// struct's field, a returned Box (a temporary destination), a Box of a &mut Vec<u8> / &mut String
use std::fmt::Write as FW;
use std::io::Write;
struct W(String);
impl FW for W { fn write_str(&mut self, s: &str) -> std::fmt::Result { self.0.push_str(s); Ok(()) } }
struct L { out: Box<dyn Write + Send> }
impl L { fn log(&mut self, m: &str) { writeln!(self.out, "[{}]", m).unwrap(); } }
fn io_ref(b: &mut Box<dyn Write>) { write!(b, "r{}\n", 1).unwrap(); }
fn fmt_ref(b: &mut Box<dyn FW>) { write!(b, "{}-{}", 1, 2).unwrap(); }
fn sink() -> Box<dyn Write> { Box::new(std::io::sink()) }
fn main() {
    let mut s = String::new();
    {
        let mut b: Box<dyn FW> = Box::new(&mut s);
        write!(b, "x{}", 1).unwrap();
        writeln!(b, "y").unwrap();
    }
    let mut v = Vec::<u8>::new();
    {
        let mut b: Box<dyn Write> = Box::new(&mut v);
        write!(b, "v{}", 2).unwrap();
        writeln!(b).unwrap();
    }
    write!(sink(), "lost").unwrap();
    let mut out: Box<dyn Write> = Box::new(std::io::stdout());
    io_ref(&mut out);
    write!(out, "o{}\n", 3).unwrap();
    out.flush().unwrap();
    let mut l = L { out: Box::new(std::io::stdout()) };
    l.log("a");
    l.log("b");
    let mut w: Box<dyn FW> = Box::new(W(String::new()));
    fmt_ref(&mut w);
    write!(w, "!").unwrap();
    println!("{:?} {:?}", s, String::from_utf8(v).unwrap());
}
