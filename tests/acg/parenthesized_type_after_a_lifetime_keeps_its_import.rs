// A parenthesized type after a reference's lifetime, `&'pin (BytesMut)` (pin-project's projection fields): a type,
// not a call `pin(BytesMut)`, so the import of the struct it names is kept where another module has one of the name
#![allow(unused_parens)]
mod bytes {
    #[derive(Debug, Default)]
    pub struct BytesMut {
        pub data: Vec<u8>,
    }
}
mod codec {
    pub mod encode {
        use crate::bytes::BytesMut;
        pub struct Encoded {
            pub buf: BytesMut,
        }
        pub struct Projection<'pin> {
            pub buf: &'pin (BytesMut),
            pub pair: (&'pin (BytesMut), u8),
        }
        impl Encoded {
            pub fn project<'pin>(&'pin self) -> Projection<'pin> {
                Projection { buf: &self.buf, pair: (&self.buf, 2) }
            }
        }
    }
}
mod other {
    #[allow(dead_code)]
    pub struct BytesMut;
}
fn main() {
    let _ = other::BytesMut;
    let e = codec::encode::Encoded { buf: bytes::BytesMut { data: vec![1, 2, 3] } };
    let p = e.project();
    println!("{} {:?} {}", p.buf.data.len(), p.pair.0, p.pair.1);
}
