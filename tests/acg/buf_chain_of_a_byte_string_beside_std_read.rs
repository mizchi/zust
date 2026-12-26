// `b"0\r\n".chain(next)` under `use bytes::Buf` alone is bytes' `impl Buf for &[u8]`'s chain, not std's `impl Read for
// &[u8]`'s, which the module does not import (hyper's encode.rs, `b"0\r\n".chain(Bytes::from(buf)).chain(b"\r\n")`).
// "multiple applicable items in scope for `chain`" before, where the program names std's Read::chain elsewhere.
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
    impl Buf for &[u8] {
        fn remaining(&self) -> usize {
            self.len()
        }
    }
}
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
    let c = b"0\r\n".chain(Payload(vec![1, 2])).chain(b"\r\n" as &'static [u8]);
    let d = (&b"xyz"[..]).chain(&b"w"[..]);
    println!("{} {} {} {}", s, c.remaining(), c.a.b.0.len(), d.remaining());
}
