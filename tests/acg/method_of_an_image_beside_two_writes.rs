// exr's `Image { .. }.write()` in a module that imports `std::io::Write`, beside a third `write` with a const parameter in
// another module.

mod bits {
    pub trait BitWrite {
        fn put(&mut self, b: bool);
    }
    pub trait BitWrite2 {
        fn write<const BITS: u32, U: Into<u32>>(&mut self, value: U);
        fn write_bit(&mut self, b: bool);
    }
    impl<W: BitWrite> BitWrite2 for W {
        fn write<const BITS: u32, U: Into<u32>>(&mut self, value: U) {
            let v: u32 = value.into();
            for i in 0..BITS {
                self.put(v >> i & 1 == 1);
            }
        }
        fn write_bit(&mut self, b: bool) {
            self.put(b);
        }
    }
    impl BitWrite for Vec<bool> {
        fn put(&mut self, b: bool) {
            self.push(b);
        }
    }
}
mod img {
    pub struct Image<L> {
        pub layers: L,
    }
    pub struct Options<'img, L, P> {
        image: &'img Image<L>,
        progress: P,
    }
    pub trait Writable<'img, L>: Sized {
        fn write(self) -> Options<'img, L, fn(f64)>;
    }
    fn ignore(_: f64) {}
    impl<'img, L> Writable<'img, L> for &'img Image<L> {
        fn write(self) -> Options<'img, L, fn(f64)> {
            Options {
                image: self,
                progress: ignore,
            }
        }
    }
    impl<L: std::fmt::Debug, P: Fn(f64)> Options<'_, L, P> {
        pub fn text(self) -> String {
            (self.progress)(1.0);
            format!("{:?}", self.image.layers)
        }
    }
    pub mod prelude {
        pub use super::{Image, Writable};
    }
}
mod user {
    use super::img::prelude::*;
    use std::io::{Seek, Write};
    pub fn text(n: u8, mut w: impl Write + Seek) -> String {
        w.write(&[n]).unwrap();
        w.write_all(&[n]).unwrap();
        Image { layers: vec![n, 2] }.write().text()
    }
}
fn main() {
    use bits::BitWrite2;
    let mut v = vec![];
    v.write::<3, u8>(5);
    v.write_bit(true);
    let c = 1;
    println!("{} {v:?}", user::text(1, std::io::Cursor::new(vec![0u8; 4])));
    println!("{c:?}");
}
