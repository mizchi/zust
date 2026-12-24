// A by-value default method of a trait with an impl for `&mut T` (bytes'
// `impl<T: Buf + ?Sized> Buf for &mut T`), called on a `&mut B` receiver
// in a generic method: Self is the reborrowed `&mut B`, so `take(self)`
// moves only the reference, and what the adapter consumes advances the
// value behind it. Std's Read, with its own `take(self)` and
// `impl<R: Read> Read for &mut R`, is in the program too.
use std::io::Read;

trait Buf {
    fn remaining(&self) -> usize;
    fn advance(&mut self, n: usize);
    fn take(self, limit: usize) -> Take<Self>
    where
        Self: Sized,
    {
        Take { inner: self, limit }
    }
}

struct Take<T> {
    inner: T,
    limit: usize,
}

impl<T: Buf + ?Sized> Buf for &mut T {
    fn remaining(&self) -> usize {
        (**self).remaining()
    }
    fn advance(&mut self, n: usize) {
        (**self).advance(n)
    }
}

impl<T: Buf> Buf for Take<T> {
    fn remaining(&self) -> usize {
        self.inner.remaining().min(self.limit)
    }
    fn advance(&mut self, n: usize) {
        self.inner.advance(n);
        self.limit -= n;
    }
}

impl Buf for Vec<u8> {
    fn remaining(&self) -> usize {
        self.len()
    }
    fn advance(&mut self, n: usize) {
        self.drain(..n);
    }
}

struct Data<B> {
    payload: B,
}

impl<B> Data<B> {
    fn payload_mut(&mut self) -> &mut B {
        &mut self.payload
    }
}

struct Writer {
    out: std::io::Cursor<Vec<u8>>,
}

impl Writer {
    fn put<T: Buf>(&mut self, mut src: T) -> usize {
        let n = src.remaining();
        self.out.get_mut().push(n as u8);
        src.advance(n);
        n
    }

    fn send<B: Buf>(&mut self, v: &mut Data<B>) -> usize {
        let n = self.put(v.payload_mut().take(3));
        n + v.payload_mut().remaining()
    }
}

fn main() {
    let mut w = Writer { out: std::io::Cursor::new(vec![]) };
    let mut d = Data { payload: vec![1u8, 2, 3, 4, 5] };
    println!("{}", w.send(&mut d));
    println!("{:?}", d.payload);
    println!("{}", w.send(&mut d));
    println!("{:?} {:?}", d.payload, w.out.get_ref());

    let mut r = std::io::Cursor::new(vec![7u8, 8, 9]).take(2);
    let mut s = vec![];
    r.read_to_end(&mut s).unwrap();
    println!("{:?}", s);
}
