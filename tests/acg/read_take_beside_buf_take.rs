// A program with std::io::Read in scope and a trait of its own whose `take(self, usize)` is not Read's:
// bytes' Buf::take of a `&mut` receiver, of a parameter bounded by Buf and of Self in Buf's own default
// method, beside Read's `take(self, u64)` of real readers. And `c.by_ref()` of a Cursor<Vec<u8>> when
// Write is not imported (Read's, not ambiguous).
use std::collections::VecDeque;
use std::io::{BufRead, Cursor, Read};

pub struct Take<T> {
    inner: T,
    limit: usize,
}

pub trait Buf {
    fn remaining(&self) -> usize;
    fn take(self, limit: usize) -> Take<Self>
    where
        Self: Sized,
    {
        Take { inner: self, limit }
    }
    fn copy(&mut self, len: usize) -> usize {
        let t = self.take(len);
        t.limit + t.inner.remaining()
    }
}

impl<T: Buf + ?Sized> Buf for &mut T {
    fn remaining(&self) -> usize {
        (**self).remaining()
    }
}

impl Buf for &[u8] {
    fn remaining(&self) -> usize {
        self.len()
    }
}

struct BufList<T> {
    bufs: VecDeque<T>,
}

impl<T: Buf> Buf for BufList<T> {
    fn remaining(&self) -> usize {
        self.bufs.iter().map(|b| b.remaining()).sum()
    }
}

impl<T: Buf> BufList<T> {
    fn limited(&mut self, len: usize) -> usize {
        let t = self.take(len);
        t.limit + t.inner.remaining()
    }
}

fn through<R: Buf>(r: &mut R, len: usize) -> usize {
    let t = r.take(len);
    t.limit + t.inner.remaining()
}

fn first<R: Read>(r: R, n: u64) -> String {
    let mut s = String::new();
    r.take(n).read_to_string(&mut s).unwrap();
    s
}

fn first_mut<R: BufRead>(r: &mut R, n: u64) -> String {
    let mut s = String::new();
    r.take(n).read_to_string(&mut s).unwrap();
    s
}

fn main() {
    let mut list = BufList { bufs: VecDeque::new() };
    list.bufs.push_back(&b"abc"[..]);
    println!("{}", list.limited(2));
    let mut b: &[u8] = b"abcd";
    println!("{}", through(&mut b, 1));
    println!("{}", b.copy(3));

    println!("{}", first(&b"hello"[..], 3));
    let mut c = Cursor::new(b"world".to_vec());
    println!("{}", first_mut(&mut c, 2));
    let mut s = String::new();
    c.by_ref().take(2).read_to_string(&mut s).unwrap();
    println!("{s}");
    println!("{}", first(c, 10));
}
