#![allow(dead_code)]

trait Resolve {
    type Output;
    fn resolve(&self) -> Self::Output;
}

trait Unrelated {
    type Output: ?Sized;
}

impl Unrelated for &[u8] {
    type Output = [u8];
}

impl Resolve for &[u8] {
    type Output = Vec<u8>;
    fn resolve(&self) -> Self::Output {
        self.to_vec()
    }
}

impl<T: Resolve + ?Sized> Resolve for &T {
    type Output = T::Output;
    fn resolve(&self) -> Self::Output {
        (**self).resolve()
    }
}

fn main() {
    let bytes: &[u8] = &[8, 3, 12];
    assert_eq!(bytes.resolve()[1], 3);
    println!("{}", bytes.resolve().len());
}
