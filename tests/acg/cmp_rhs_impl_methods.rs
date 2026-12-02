// The method forms of a struct's comparison impls for other right-hand sides (bytes' BytesMut): `a.eq(&r)` /
// `a.partial_cmp(&r)` call `impl PartialEq<R> for S` / `impl PartialOrd<R> for S` by the argument's type, as `==` does,
// and `**self` of a `Deref<Target = [u8]>` type is the slice.
use std::cmp;
use std::ops::{Deref, DerefMut};

pub struct BM {
    v: Vec<u8>,
}
impl Deref for BM {
    type Target = [u8];
    fn deref(&self) -> &[u8] {
        &self.v
    }
}
impl PartialEq for BM {
    fn eq(&self, o: &BM) -> bool {
        self.v == o.v
    }
}
impl PartialOrd for BM {
    fn partial_cmp(&self, o: &BM) -> Option<cmp::Ordering> {
        self.v.partial_cmp(&o.v)
    }
}
impl PartialEq<[u8]> for BM {
    fn eq(&self, other: &[u8]) -> bool {
        &**self == other
    }
}
impl PartialOrd<[u8]> for BM {
    fn partial_cmp(&self, other: &[u8]) -> Option<cmp::Ordering> {
        (**self).partial_cmp(other)
    }
}
impl PartialEq<str> for BM {
    fn eq(&self, other: &str) -> bool {
        &**self == other.as_bytes()
    }
}
impl PartialOrd<str> for BM {
    fn partial_cmp(&self, other: &str) -> Option<cmp::Ordering> {
        (**self).partial_cmp(other.as_bytes())
    }
}
impl PartialEq<Vec<u8>> for BM {
    fn eq(&self, other: &Vec<u8>) -> bool {
        *self == other[..]
    }
}
impl PartialOrd<Vec<u8>> for BM {
    fn partial_cmp(&self, other: &Vec<u8>) -> Option<cmp::Ordering> {
        (**self).partial_cmp(&other[..])
    }
}
impl PartialEq<BM> for Vec<u8> {
    fn eq(&self, other: &BM) -> bool {
        *other == *self
    }
}
impl PartialOrd<BM> for Vec<u8> {
    fn partial_cmp(&self, other: &BM) -> Option<cmp::Ordering> {
        other.partial_cmp(self)
    }
}

struct Inherent;
struct CustomNe;
struct Other;

impl Inherent {
    fn eq(&self, _: &Other) -> u8 {
        19
    }
}
impl PartialEq<Other> for Inherent {
    fn eq(&self, _: &Other) -> bool {
        true
    }
}
impl PartialEq<Other> for CustomNe {
    fn eq(&self, _: &Other) -> bool {
        false
    }
    fn ne(&self, _: &Other) -> bool {
        false
    }
}

struct RefCmp;
impl PartialEq<&u8> for RefCmp {
    fn eq(&self, _: &&u8) -> bool {
        false
    }
}
impl PartialEq<&mut u8> for RefCmp {
    fn eq(&self, _: &&mut u8) -> bool {
        true
    }
}

struct SliceDeref([u8; 1]);
impl SliceDeref {
    fn deref(&self) -> &[u8] {
        &[9]
    }
}
impl Deref for SliceDeref {
    type Target = [u8];
    fn deref(&self) -> &[u8] {
        &self.0
    }
}
impl DerefMut for SliceDeref {
    fn deref_mut(&mut self) -> &mut [u8] {
        &mut self.0
    }
}

fn main() {
    let b = BM { v: vec![1, 2] };
    let v = vec![1u8];
    let r = &b;
    println!("{:?} {:?} {:?}", b.partial_cmp(&v), r.partial_cmp(&v), v.partial_cmp(&b));
    println!("{} {} {} {}", b.eq(&v), b.ne(&v), b.eq(&vec![1u8, 2]), v == b);
    println!("{:?} {:?}", b.partial_cmp([1u8, 3].as_slice()), b.partial_cmp("\u{1}\u{2}"));
    println!("{} {}", b.eq([1u8, 2].as_slice()), b.eq("\u{1}"));
    let s: &str = "\u{2}";
    println!("{:?} {}", b.partial_cmp(s), b.partial_cmp(&b) == Some(cmp::Ordering::Equal));
    // (b is still usable: the method's receiver is borrowed)
    println!("{}", b.len());
    println!("{} {}", Inherent.eq(&Other), CustomNe.ne(&Other));
    let mut n = 5u8;
    println!("{} {}", RefCmp.eq(&&n), RefCmp.eq(&&mut n));
    let mut slice = SliceDeref([5]);
    let data: &[u8] = &*slice;
    println!("{}", data[0]);
    let data: &mut [u8] = &mut *slice;
    data[0] += 1;
    println!("{} {}", slice.0[0], slice.deref()[0]);
}
