// A closure that calls a `&self` getter of a captured local whose result has the impl's lifetime
// (`fn as_bytes(&self) -> &'a [u8]`): the result holds what the local holds, not the closure's borrow
// of it, so it can be returned (typed-path's `Path::parent`)
use std::marker::PhantomData;

struct Cursor<'a> { b: &'a [u8], i: usize }
impl<'a> Cursor<'a> {
    fn next_back(&mut self) -> Option<u8> {
        if self.i == 0 { None } else { self.i -= 1; Some(self.b[self.i]) }
    }
    fn as_bytes(&self) -> &'a [u8] { &self.b[..self.i] }
}
fn parent(b: &[u8]) -> Option<&[u8]> {
    let mut comps = Cursor { b, i: b.len() };
    let comp = comps.next_back();
    comp.and_then(|p| if p != b'/' { Some(comps.as_bytes()) } else { None })
}

pub trait Comps<'a>: DoubleEndedIterator<Item = u8> {
    fn as_bytes(&self) -> &'a [u8];
}
pub trait Encoding {
    type Components<'a>: Comps<'a>;
    fn components(b: &[u8]) -> Self::Components<'_>;
}
pub struct UnixComps<'a> { b: &'a [u8], i: usize }
impl<'a> Iterator for UnixComps<'a> {
    type Item = u8;
    fn next(&mut self) -> Option<u8> { None }
}
impl<'a> DoubleEndedIterator for UnixComps<'a> {
    fn next_back(&mut self) -> Option<u8> {
        if self.i == 0 { None } else { self.i -= 1; Some(self.b[self.i]) }
    }
}
impl<'a> Comps<'a> for UnixComps<'a> {
    fn as_bytes(&self) -> &'a [u8] { &self.b[..self.i] }
}
pub struct Unix;
impl Encoding for Unix {
    type Components<'a> = UnixComps<'a>;
    fn components(b: &[u8]) -> UnixComps<'_> { UnixComps { b, i: b.len() } }
}
pub struct Path<T: Encoding> { _t: PhantomData<T>, inner: Vec<u8> }
impl<T: Encoding> Path<T> {
    pub fn components(&self) -> <T as Encoding>::Components<'_> { T::components(&self.inner) }
    pub fn parent(&self) -> Option<&[u8]> {
        let mut comps = self.components();
        let comp = comps.next_back();
        comp.and_then(|p| if p != b'/' { Some(comps.as_bytes()) } else { None })
    }
}

fn main() {
    println!("{:?} {:?}", parent(b"ab/c"), parent(b"ab/"));
    let p: Path<Unix> = Path { _t: PhantomData, inner: b"x/yz".to_vec() };
    println!("{:?}", p.parent());
}
