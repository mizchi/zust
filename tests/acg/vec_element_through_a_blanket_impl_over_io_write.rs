// The element of a `Vec::new()` passed as `&mut v` to a `W: Write` of the program's own trait, whose impls that may fit
// are one blanket impl over std's io::Write (ciborium-io's `impl<T: std::io::Write> Write for T` beside ciborium-ll's
// `impl<W: Write> Write for Encoder<W>`, ciborium's `into_writer(v1, &mut bytes1)`): u8, the one Vec std's io::Write
// has an impl for, through the blanket impl's bound ("cannot infer type parameter `T`" before)
mod io {
    pub trait Write {
        type Error;
        fn write_bytes(&mut self, data: &[u8]) -> Result<(), Self::Error>;
    }

    impl<T: std::io::Write> Write for T {
        type Error = std::io::Error;
        fn write_bytes(&mut self, data: &[u8]) -> Result<(), Self::Error> {
            std::io::Write::write_all(self, data)
        }
    }

    pub struct Encoder<W>(pub W);

    impl<W: Write> Write for Encoder<W> {
        type Error = W::Error;
        fn write_bytes(&mut self, data: &[u8]) -> Result<(), Self::Error> {
            self.0.write_bytes(data)
        }
    }
}

mod ser {
    use crate::io::{Encoder, Write};

    pub fn into_writer<T: ?Sized + std::fmt::Debug, W: Write>(value: &T, writer: W) -> Result<(), W::Error>
    where
        W::Error: core::fmt::Debug,
    {
        let mut encoder = Encoder(writer);
        encoder.write_bytes(format!("{:?}", value).as_bytes())
    }
}

fn canonical_cmp(v1: &u32, v2: &u32) -> std::cmp::Ordering {
    let mut bytes1 = Vec::new();
    let _ = crate::ser::into_writer(v1, &mut bytes1);
    let mut bytes2 = Vec::new();
    let _ = crate::ser::into_writer(v2, &mut bytes2);
    match bytes1.len().cmp(&bytes2.len()) {
        std::cmp::Ordering::Equal => bytes1.cmp(&bytes2),
        x => x,
    }
}

fn main() {
    let mut out = Vec::new();
    let r = ser::into_writer("ab", &mut out);
    println!("{:?} {:?} {:?} {:?}", canonical_cmp(&12, &3), canonical_cmp(&12, &13), r.is_ok(), out);
}
