// A Vec's split / chunk_by (the slice's), a range of a struct that derefs to an array or a Vec, a slice impl's
// fn called by `Self::` / `<[T] as Tr>::`, a program's own `next_back` that iterates nothing, and a method of an
// `Arc<dyn Tr>` beside `impl<T: Tr> Tr for Arc<T>`.
use std::ops::{Deref, DerefMut};
use std::ptr::{slice_from_raw_parts, NonNull};
use std::sync::Arc;

// (whoami: a loop over a Vec's split has `&[u8]` items while its body is inferred)
fn last_fields(text: Vec<u8>) -> Vec<String> {
    let mut out = Vec::new();
    for p in text.split(|b| *b == b'\n') {
        let p = p.strip_suffix(b"\r").unwrap_or(p);
        if !p.is_empty() {
            out.push(String::from_utf8_lossy(p).into_owned());
        }
    }
    out
}

fn groups(v: Vec<u8>) -> Vec<usize> {
    v.chunk_by(|a, b| a == b).map(|g| g.len()).collect()
}

// (blake3: `self.buf[a..][..n].copy_from_slice(..)` with `buf: Aligned64` and `Target = [u8; 64]`)
#[derive(Clone, Copy)]
struct Aligned([u8; 8]);
impl Deref for Aligned {
    type Target = [u8; 8];
    fn deref(&self) -> &[u8; 8] { &self.0 }
}
impl DerefMut for Aligned {
    fn deref_mut(&mut self) -> &mut [u8; 8] { &mut self.0 }
}
struct Buf { buf: Aligned, len: u8 }
impl Buf {
    fn fill(&mut self, input: &mut &[u8]) {
        let take = std::cmp::min(8 - self.len as usize, input.len());
        self.buf[self.len as usize..][..take].copy_from_slice(&input[..take]);
        self.len += take as u8;
        *input = &input[take..];
    }
}

// (globset: `self.tokens[start..].is_empty()` with `Target = Vec<Token>`)
#[derive(Debug, Clone, PartialEq)]
enum Token { Star, Lit(char) }
#[derive(Default)]
struct Tokens(Vec<Token>);
impl Deref for Tokens {
    type Target = Vec<Token>;
    fn deref(&self) -> &Vec<Token> { &self.0 }
}
impl DerefMut for Tokens {
    fn deref_mut(&mut self) -> &mut Vec<Token> { &mut self.0 }
}

// (metrics: `Self::borrowed_from_parts(ptr, m)` in `impl<T: Clone> Cowable for [T]`, its `*const [T]`'s
// `as_ref().unwrap().to_vec()`)
trait Cowable {
    type Pointer;
    fn borrowed_from_parts(ptr: NonNull<Self::Pointer>, len: usize) -> *const Self;
    fn clone_from_parts(ptr: NonNull<Self::Pointer>, len: usize) -> Vec<Self::Pointer>;
}
impl<T: Clone> Cowable for [T] {
    type Pointer = T;
    fn borrowed_from_parts(ptr: NonNull<T>, len: usize) -> *const Self {
        slice_from_raw_parts(ptr.as_ptr(), len) as *const _
    }
    fn clone_from_parts(ptr: NonNull<T>, len: usize) -> Vec<T> {
        let vec_ptr = Self::borrowed_from_parts(ptr, len);
        unsafe { vec_ptr.as_ref().unwrap().to_vec() }
    }
}
fn by_qualified_path(ptr: NonNull<u16>) -> Vec<u16> {
    let p = <[u16] as Cowable>::borrowed_from_parts(ptr, 2);
    unsafe { p.as_ref().unwrap().to_vec() }
}

// (a program's own `next_back`: none of the prelude's iterators' `next_back`, nor their traits')
struct Cursor { at: usize }
impl Cursor {
    fn next_back(&mut self) -> Option<usize> {
        if self.at == 0 { None } else { self.at -= 1; Some(self.at) }
    }
}

// (metrics: `c.increment(v)` of an `Arc<dyn CounterFn + Send + Sync>` is the object's, the impl for `Arc<T>` asks
// a sized T; of an `Arc<C>` it is the impl's. The same of a default method, `c.many(v, n)`, and of a Box's)
pub trait CounterFn {
    fn increment(&self, value: u64) -> u64;
    fn many(&self, value: u64, count: u64) -> u64 { (0..count).map(|_| self.increment(value)).sum() }
}
impl<T> CounterFn for Arc<T> where T: CounterFn {
    fn increment(&self, value: u64) -> u64 { (**self).increment(value + 100) }
}
impl<T: CounterFn> CounterFn for Box<T> {
    fn increment(&self, value: u64) -> u64 { (**self).increment(value + 1000) }
}
struct Plain;
impl CounterFn for Plain { fn increment(&self, v: u64) -> u64 { v } }
struct Counter { inner: Option<Arc<dyn CounterFn + Send + Sync>>, boxed: Box<dyn CounterFn> }
impl Counter {
    fn increment(&self, value: u64) -> u64 { if let Some(c) = &self.inner { c.increment(value) } else { 0 } }
    fn many(&self, value: u64, count: u64) -> u64 {
        if let Some(ref c) = self.inner { c.many(value, count) + self.boxed.many(value, count) } else { 0 }
    }
}
trait Named { fn name(&self) -> &'static str; }
impl Named for u8 { fn name(&self) -> &'static str { "u8" } }
impl<T> Named for Arc<T> { fn name(&self) -> &'static str { "arc" } }

fn main() {
    let c = Counter { inner: Some(Arc::new(Plain)), boxed: Box::new(Plain) };
    let a = Arc::new(Plain);
    let d: Arc<dyn Named> = Arc::new(1u8);
    println!("{} {} {} {}", c.increment(3), a.increment(1), d.name(), Arc::new(2u8).name());
    println!("{} {} {}", c.many(2, 3), a.many(1, 2), Box::new(Plain).many(1, 1));
    println!("{:?}", last_fields(b"a\r\nbc\n\nd".to_vec()));
    println!("{:?}", groups(vec![1, 1, 2, 3, 3, 3]));
    let mut b = Buf { buf: Aligned([0; 8]), len: 0 };
    let mut input: &[u8] = b"hello";
    b.fill(&mut input);
    let mut more: &[u8] = b"world";
    b.fill(&mut more);
    println!("{} {:?} {:?} {}", b.len, &b.buf[..], more, b.buf[2..].len());
    let mut t = Tokens::default();
    t.push(Token::Star);
    t.push(Token::Lit('x'));
    println!("{} {} {:?} {}", t[0..].is_empty(), t[2..].is_empty(), t[1..].first(), t[..1].len());
    let v = vec![String::from("p"), String::from("q")];
    let ptr = NonNull::new(v.as_ptr() as *mut String).unwrap();
    println!("{:?}", <[String] as Cowable>::clone_from_parts(ptr, 2));
    let w = [7u16, 9];
    println!("{:?}", by_qualified_path(NonNull::new(w.as_ptr() as *mut u16).unwrap()));
    let mut c = Cursor { at: 2 };
    println!("{:?} {:?} {:?}", c.next_back(), c.next_back(), c.next_back());
}
