// exr's `Image { .. }.write()` beside bitstream-io's `write` of a blanket impl in a module whose trait the caller does not
// import.

mod bits {
    pub trait BitWrite {
        fn put(&mut self, b: bool);
    }
    pub trait BitWrite2 {
        fn write(&mut self, bits: u32, value: u32);
        fn write_bit(&mut self, b: bool);
    }
    impl<W: BitWrite> BitWrite2 for W {
        fn write(&mut self, bits: u32, value: u32) {
            for i in 0..bits {
                self.put(value >> i & 1 == 1);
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
fn text(n: u8) -> String {
    use img::prelude::*;
    Image { layers: vec![n, 2] }.write().text()
}
fn main() {
    use bits::BitWrite2;
    let mut v = vec![];
    v.write(3, 5);
    v.write_bit(true);
    println!("{} {v:?}", text(1));
}
