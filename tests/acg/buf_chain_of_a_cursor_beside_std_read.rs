// A `&mut Cursor<Vec<u8>>` is a std Read and a Buf of the program's (bytes' `impl<T: Buf + ?Sized> Buf for &mut T`):
// `(&mut cursor).chain(next)` under `use bytes::Buf` alone is Buf::chain, as rustc's probe takes only the traits in
// scope, not std's Read::chain, which the module does not import, nor the blanket AsyncReadExt's (h2's
// `(&mut self.encoder.buf).chain(frame.payload_mut())`). "`&mut Payload: AsyncRead` is not satisfied" before.
use std::io::Cursor;
mod bytes {
    pub trait Buf {
        fn remaining(&self) -> usize;
        fn chain<U: Buf>(self, next: U) -> Chain<Self, U>
        where
            Self: Sized,
        {
            Chain { a: self, b: next }
        }
    }
    pub struct Chain<T, U> {
        pub a: T,
        pub b: U,
    }
    impl<T: Buf, U: Buf> Buf for Chain<T, U> {
        fn remaining(&self) -> usize {
            self.a.remaining() + self.b.remaining()
        }
    }
    impl<T: Buf + ?Sized> Buf for &mut T {
        fn remaining(&self) -> usize {
            (**self).remaining()
        }
    }
    impl<T: AsRef<[u8]>> Buf for std::io::Cursor<T> {
        fn remaining(&self) -> usize {
            self.get_ref().as_ref().len() - self.position() as usize
        }
    }
}
mod aio {
    pub trait AsyncRead {
        fn poll(&mut self) -> usize;
    }
    pub struct Chain<T, U> {
        pub a: T,
        pub b: U,
    }
    pub trait AsyncReadExt: AsyncRead {
        fn chain<R: AsyncRead>(self, next: R) -> Chain<Self, R>
        where
            Self: Sized,
        {
            Chain { a: self, b: next }
        }
    }
    impl<R: AsyncRead + ?Sized> AsyncReadExt for R {}
    impl<T: AsRef<[u8]> + Unpin> AsyncRead for std::io::Cursor<T> {
        fn poll(&mut self) -> usize {
            self.get_ref().as_ref().len()
        }
    }
    impl<T: AsyncRead + ?Sized + Unpin> AsyncRead for &mut T {
        fn poll(&mut self) -> usize {
            (**self).poll()
        }
    }
}
use aio::AsyncRead;
use bytes::Buf;
struct Payload(Vec<u8>);
impl Buf for Payload {
    fn remaining(&self) -> usize {
        self.0.len()
    }
}
fn main() {
    let mut s = String::new();
    std::io::Read::read_to_string(&mut std::io::Read::chain(&b"ab"[..], &b"c"[..]), &mut s).unwrap();
    let mut cur = Cursor::new(vec![1u8, 2, 3]);
    cur.set_position(1);
    let mut p = Payload(vec![4, 5]);
    let buf = (&mut cur).chain(&mut p);
    println!("{} {} {}", s, buf.remaining(), buf.b.0.len());
    println!("{}", (&mut cur).poll());
}
