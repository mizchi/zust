// A glob of std::io, `use std::io::*;` (proptest's arbitrary/_std/io.rs), brings io's own `Error`, `Lines`, `Take`,
// `Chain`, `Empty`, `Repeat` and `Bytes` and its fns `empty` / `repeat` / `copy`, not the names that str, Iterator or
// std::error have; an explicit import of each does the same. Locals and params of those names stay locals.
use std::io::*;

trait Name {
    fn name(&self) -> String;
}
impl Name for Empty {
    fn name(&self) -> String { "empty".into() }
}
impl Name for Sink {
    fn name(&self) -> String { "sink".into() }
}
impl Name for Repeat {
    fn name(&self) -> String { "repeat".into() }
}
impl<A: Read, B: Read> Name for Chain<A, B> {
    fn name(&self) -> String { "chain".into() }
}
impl<A: Read> Name for Take<A> {
    fn name(&self) -> String { format!("take {}", self.limit()) }
}
impl<A: BufRead> Name for Lines<A> {
    fn name(&self) -> String { "lines".into() }
}
impl<A> Name for Cursor<A> {
    fn name(&self) -> String { format!("cursor {}", self.position()) }
}
impl<A: Read> Name for Bytes<A> {
    fn name(&self) -> String { "bytes".into() }
}

mod explicit {
    use std::io::{BufRead, Chain, Cursor, Empty, Lines, Read, empty};
    pub fn kinds() -> (usize, usize, Vec<String>) {
        let mut e: Empty = empty();
        let mut buf = Vec::new();
        let n = e.read_to_end(&mut buf).unwrap();
        let c: Chain<Cursor<Vec<u8>>, Cursor<Vec<u8>>> = Cursor::new(b"ab".to_vec()).chain(Cursor::new(b"c".to_vec()));
        let ls: Lines<Cursor<&[u8]>> = Cursor::new(&b"x\ny"[..]).lines();
        (n, c.bytes().count(), ls.map(|l| l.unwrap()).collect())
    }
}

fn twice(repeat: u8) -> u8 {
    repeat * 2
}

fn locals() {
    let empty = vec![0u8; 0].is_empty();
    let copy = |x: u8| x + 1;
    println!("{} {} {}", empty, twice(4), copy(5));
}

fn main() {
    locals();
    let mut out = String::new();
    let mut e = empty();
    let mut buf = Vec::new();
    e.read_to_end(&mut buf).unwrap();
    out.push_str(&format!("{} {} ", e.name(), buf.len()));
    let mut s = sink();
    s.write_all(b"abc").unwrap();
    out.push_str(&s.name());
    let mut r = repeat(7).take(3);
    let mut b3 = Vec::new();
    r.read_to_end(&mut b3).unwrap();
    println!("{} {} {:?} {}", out, r.name(), b3, repeat(1).name());
    let mut copied = Vec::new();
    let n = copy(&mut Cursor::new(b"xyz".to_vec()), &mut copied).unwrap();
    println!("{} {:?}", n, copied);
    println!("{}", Cursor::new(b"ab\ncd".to_vec()).name());
    println!("{}", Cursor::new(b"x".to_vec()).chain(Cursor::new(b"y".to_vec())).name());
    let ls = Cursor::new(b"l1\nl2".to_vec()).lines();
    println!("{} {:?}", ls.name(), Cursor::new(b"l1\nl2".to_vec()).lines().map(|l| l.unwrap()).collect::<Vec<_>>());
    println!("{}", Cursor::new(b"q".to_vec()).bytes().name());
    let err = Error::new(ErrorKind::Other, "bad");
    println!("{:?} {}", err.kind(), err);
    println!("{:?}", explicit::kinds());
}
