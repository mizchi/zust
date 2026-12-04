// `From::from(&self[..])` where `self` indexes through its `Deref<Target = [u8]>`: the argument is a `&[u8]`, so the
// `From<&[u8]>` impl is the one called, not the first of the type's `From` impls (bytes' `BytesMut::clone`)
use std::ops::Deref;
struct B(Vec<u8>);
struct M(Vec<u8>);
impl Deref for M {
    type Target = [u8];
    fn deref(&self) -> &[u8] {
        &self.0
    }
}
impl From<B> for M {
    fn from(b: B) -> M {
        M(b.0)
    }
}
impl<'a> From<&'a [u8]> for M {
    fn from(s: &'a [u8]) -> M {
        M(s.to_vec())
    }
}
impl<'a> From<&'a str> for M {
    fn from(s: &'a str) -> M {
        M(s.as_bytes().to_vec())
    }
}
impl Clone for M {
    fn clone(&self) -> M {
        M::from(&self[..])
    }
}
fn main() {
    let m = M::from(B(vec![1, 2, 3]));
    let c = m.clone();
    println!("{:?} {}", &c[..], M::from("ab").len());
}
