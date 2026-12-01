// #504 review: char::try_from(u8)'s error is Infallible; a Vec's own try_into and a named trait's are theirs; a
// `<[_; 2]>::try_from(v)` takes the Vec's element; `.into()` a `Box<[T]>` by a later use; a `use` tree beside a glob
use std::convert::{Infallible, TryFrom};
trait Make {
    fn try_into(self) -> Option<[u8; 2]>;
}
impl Make for Vec<u8> {
    fn try_into(self) -> Option<[u8; 2]> { Some([9, 9]) }
}
fn consume(b: Box<[u32]>) -> usize { b.len() }
mod m {
    #[allow(dead_code)]
    #[derive(Debug, Clone, Copy)]
    pub enum A { X, Z }
    #[allow(dead_code)]
    #[derive(Debug, Clone, Copy)]
    pub enum B { X, W }
    pub fn f() -> (A, B) {
        use self::A::*;
        #[allow(unused_imports)]
        use self::B::{X as Y};
        (X, B::W)
    }
}
fn main() {
    let c: Result<char, Infallible> = char::try_from(65u8);
    println!("{:?} {:?}", c, char::try_from(0xD800u32).is_err());
    let out: Option<[u8; 2]> = Make::try_into(vec![1u8, 2]);
    let arr = <[_; 2]>::try_from(vec![1u8, 2]).unwrap();
    let b = vec![7u32, 8].into();
    println!("{:?} {:?} {} {:?}", out, arr, consume(b), m::f());
}
