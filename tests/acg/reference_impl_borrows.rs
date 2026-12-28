// What the results of the methods of an `impl T for &X` borrow: the arguments they name, not the reference passed for
// self, and the receiver is held only until the call
use std::fmt::Debug;

// (http's HeaderMap: the entry borrows the map, not the key)
struct Map<T> {
    v: Vec<(String, T)>,
}
struct Entry<'a, T>(&'a mut Map<T>);
impl<'a, T: Clone> Entry<'a, T> {
    fn add(self, k: &str, x: T) -> usize {
        self.0.v.push((k.to_string(), x));
        self.0.v.len()
    }
}
trait Key {
    fn try_entry<T>(self, map: &mut Map<T>) -> Option<Entry<'_, T>>;
    fn look<T>(self, map: &Map<T>) -> Option<(&String, &T)>;
}
impl<'k> Key for &'k str {
    fn try_entry<T>(self, map: &mut Map<T>) -> Option<Entry<'_, T>> {
        if self.len() > 1 { Some(Entry(map)) } else { None }
    }
    fn look<T>(self, map: &Map<T>) -> Option<(&String, &T)> {
        map.v.iter().find(|x| x.0 == self).map(|x| (&x.0, &x.1))
    }
}
impl Key for String {
    fn try_entry<T>(self, map: &mut Map<T>) -> Option<Entry<'_, T>> {
        self.as_str().try_entry(map)
    }
    fn look<T>(self, map: &Map<T>) -> Option<(&String, &T)> {
        self.as_str().look(map)
    }
}
fn find(m: &Map<u8>, n: u8) -> Option<(&String, &u8)> {
    let key = format!("k{}", n);
    let key = key.as_str();
    key.look(m)
}

// (toml_parser's Source: what an argument holds)
#[derive(Clone, Copy)]
struct Span {
    a: usize,
    b: usize,
}
struct Source<'i> {
    input: &'i str,
}
#[derive(Debug)]
struct Raw<'i> {
    raw: &'i str,
    len: usize,
}
trait Index {
    fn get<'i>(self, s: &Source<'i>) -> Option<Raw<'i>>;
    fn raw<'i>(self, s: &Source<'i>) -> Raw<'i>;
}
impl Index for Span {
    fn get<'i>(self, s: &Source<'i>) -> Option<Raw<'i>> {
        (&self).get(s)
    }
    fn raw<'i>(self, s: &Source<'i>) -> Raw<'i> {
        (&self).raw(s)
    }
}
impl<'a> Index for &'a Span {
    fn get<'i>(self, s: &Source<'i>) -> Option<Raw<'i>> {
        s.input.get(self.a..self.b).map(|raw| Raw { raw, len: self.b - self.a })
    }
    fn raw<'i>(self, s: &Source<'i>) -> Raw<'i> {
        Raw { raw: s.input, len: self.b }
    }
}

// (toml_parser's Stream: the slices do not borrow the stream)
trait Stream {
    type Slice;
    fn next_slice(&mut self, n: usize) -> Self::Slice;
}
impl<'i> Stream for &'i str {
    type Slice = &'i str;
    fn next_slice(&mut self, n: usize) -> Self::Slice {
        let (a, b) = self.split_at(n);
        *self = b;
        a
    }
}
fn parts<'i>(mut stream: &'i str) -> Vec<&'i str> {
    let mut v = vec![];
    while !stream.is_empty() {
        let n = stream.find('_').unwrap_or_else(|| stream.len());
        let part = stream.next_slice(n);
        if !stream.is_empty() {
            stream.next_slice(1);
        }
        v.push(part);
    }
    v
}

// (bytes' Buf: the `&mut` of the receiver is taken after the arguments are evaluated)
trait Buf {
    fn remaining(&self) -> usize;
    fn advance(&mut self, n: usize) -> usize;
}
impl<'a> Buf for &'a [u8] {
    fn remaining(&self) -> usize {
        self.len()
    }
    fn advance(&mut self, n: usize) -> usize {
        *self = &self[n..];
        n
    }
}

// (object's ReadRef: a Vec has its own `len`)
trait ReadRef {
    fn len(self) -> Result<u64, ()>;
}
impl<'a> ReadRef for &'a [u8] {
    fn len(self) -> Result<u64, ()> {
        Ok(self.len() as u64)
    }
}

// (quinn-udp's `libc::c_int::from(n)`: std's impl, through a module's alias)
mod c {
    #[allow(non_camel_case_types)]
    pub type c_int = i32;
}
trait From2 {
    fn from(n: u8) -> Self;
}
impl From2 for u16 {
    fn from(n: u8) -> u16 {
        n as u16 + 1
    }
}

fn show<T: Debug>(what: &str, t: T) {
    println!("{}: {:?}", what, t);
}

fn main() {
    let mut m = Map { v: vec![("k1".to_string(), 1u8), ("k2".to_string(), 5)] };
    show("entry", String::from("abc").try_entry(&mut m).is_some());
    let n = {
        let s = String::from("ab");
        let entry = s.as_str().try_entry(&mut m);
        entry.map(|e| e.add("k3", 7))
    };
    show("added", n);
    show("find", (find(&m, 2), find(&m, 4), String::from("k3").look(&m)));

    let text = String::from("abcdef");
    let raws = {
        let s = Source { input: &text };
        let sp = Span { a: 1, b: 3 };
        (sp.get(&s), (&sp).get(&s), sp.raw(&s), (&sp).raw(&s))
    };
    show("raws", raws);
    show("parts", parts("ab_c_d"));

    let bytes = vec![1u8, 2, 3, 4];
    let mut b = &bytes[..];
    show("one", b.advance(b.remaining() - 1));
    show("rest", (b, b.len()));
    show("all", b.advance(b.remaining()));

    let mut r = vec![0; 3];
    let i: usize = 500;
    if r.len() > 2 {
        r[0] = i;
    }
    show("vec", r);
    show("alias", (c::c_int::from(3u8), <u16 as From2>::from(3)));
    show("read", ReadRef::len(&bytes[1..]));
}
