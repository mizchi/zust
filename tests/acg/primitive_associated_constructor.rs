use std::ops::Add;

#[derive(Debug)]
struct C<T> {
    re: T,
    im: T,
}

impl<T> C<T> {
    fn new(re: T, im: T) -> Self {
        C { re, im }
    }
}

impl Add<C<u32>> for u32 {
    type Output = C<u32>;

    fn add(self, other: C<u32>) -> Self::Output {
        Self::Output::new(self + other.re, other.im)
    }
}

fn main() {
    println!("{:?} {:?}", <&str as Mk>::build(), u32::build());
    println!("{:?}", 1u32 + C::new(2u32, 3u32));
}
trait Mk {
    type Made;
    fn build() -> Self::Made;
}
impl Mk for &str {
    type Made = C<u8>;
    fn build() -> Self::Made {
        Self::Made::new(4, 5)
    }
}
impl Mk for u32 {
    type Made = C<u8>;
    fn build() -> Self::Made {
        Self::Made::new(6, 7)
    }
}
