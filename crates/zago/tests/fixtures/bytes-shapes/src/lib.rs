// Shapes of bytes' BytesMut that the check of a library crate once rejected: `**self` of a Deref to `[u8]`, the
// method forms of comparison impls for other right-hand sides, and the forwarding impls for `&T` whose where clause
// (`where BM: PartialOrd<T>`) is on the impl.
use std::cmp;
use std::ops::Deref;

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
impl PartialEq<BM> for Vec<u8> {
    fn eq(&self, other: &BM) -> bool {
        other.eq(&self[..])
    }
}
impl<'a, T: ?Sized> PartialEq<&'a T> for BM
where
    BM: PartialEq<T>,
{
    fn eq(&self, other: &&'a T) -> bool {
        self.eq(*other)
    }
}
impl<'a, T: ?Sized> PartialOrd<&'a T> for BM
where
    BM: PartialOrd<T>,
{
    fn partial_cmp(&self, other: &&'a T) -> Option<cmp::Ordering> {
        self.partial_cmp(&**other)
    }
}
impl PartialEq<BM> for &str {
    fn eq(&self, other: &BM) -> bool {
        other.eq(*self)
    }
}
