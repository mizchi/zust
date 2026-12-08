// Shapes from quick-xml: a reference to a fn item as a closure bound, `impl Into<Cow<str>>` parameters,
// a macro's match arm binding the same name as its argument, and a `&mut` reborrowed into a type parameter
// that a where-clause fixes by its one impl.
use std::borrow::Cow;
use std::io::BufRead;

fn is_x(b: &u8) -> bool { *b == b'x' }
fn call<P: FnMut(&u8) -> bool>(mut p: P) -> bool { p(&b'x') }
fn via_generic<C: Fn(&u8) -> bool>(c: C) -> bool { call(&c) }

fn esc<'a, F: Fn(u8) -> bool>(raw: impl Into<Cow<'a, str>>, f: F) -> Cow<'a, str> {
    let raw = raw.into();
    let bytes = raw.as_bytes();
    let mut iter = bytes.iter();
    let mut n = 0;
    while let Some(_i) = iter.position(|&b| f(b)) { n += 1; }
    println!("{}", n);
    raw
}

enum ReadResult<'a> { Markup(&'a [u8]), Text(usize), Eof }
fn next_result(k: u8, data: &[u8]) -> ReadResult<'_> {
    match k { 0 => ReadResult::Markup(data), 1 => ReadResult::Text(data.len()), _ => ReadResult::Eof }
}
macro_rules! read_into {
    ($k:expr, $data:expr, $buf:ident) => {
        match next_result($k, $data) {
            ReadResult::Markup(buf) => { $buf = buf; 1 }
            ReadResult::Text(n) => n,
            ReadResult::Eof => 0,
        }
    };
}
fn markup(k: u8) -> (usize, usize) {
    let data = [7u8, 8, 9];
    let mut buf: &[u8] = &[];
    let n = read_into!(k, &data, buf);
    (n, buf.len())
}

trait Src<'b, B> { fn get(&mut self, buf: B) -> usize; }
impl<'b, R: BufRead> Src<'b, &'b mut Vec<u8>> for R {
    fn get(&mut self, buf: &'b mut Vec<u8>) -> usize {
        let n = self.fill_buf().map(|b| b.len()).unwrap_or(0);
        buf.extend(std::iter::repeat(0).take(n));
        self.consume(n);
        n
    }
}
impl<'a> Src<'a, ()> for &'a [u8] { fn get(&mut self, _b: ()) -> usize { self.len() } }
pub struct Rd<R> { r: R }
impl<R> Rd<R> {
    fn ev<'i, B>(&mut self, buf: B) -> usize where R: Src<'i, B> { self.r.get(buf) }
}
impl<R: BufRead> Rd<R> {
    pub fn all(&mut self, buf: &mut Vec<u8>) -> usize {
        loop {
            if self.ev(buf) == 0 { break; }
        }
        buf.len()
    }
}

fn main() {
    let cl = |b: &u8| *b == b'y';
    println!("{}", call(&cl));
    println!("{}", via_generic(is_x));
    println!("{}", call(&is_x));
    let mut it = b"aax".iter();
    println!("{:?}", it.position(&is_x));
    println!("{}", esc("axbxc", |b| b == b'x'));
    println!("{}", esc(String::from("x"), |b| b == b'x'));
    println!("{:?} {:?} {:?}", markup(0), markup(1), markup(2));
    let mut rd = Rd { r: std::io::Cursor::new(vec![1u8, 2, 3]) };
    let mut b = Vec::new();
    println!("{}", rd.all(&mut b));
}
