// `array.into_iter()` of a shared reference to a Copy collection: the collection is copied out (ttf-parser's cff charset.rs)
use core::marker::PhantomData;
trait FromData: Sized { fn parse(d: &[u8]) -> Option<Self>; }
#[derive(Clone, Copy, PartialEq, Debug)] struct Sid(u16);
impl FromData for Sid { fn parse(d: &[u8]) -> Option<Self> { Some(Sid(*d.first()? as u16)) } }
#[derive(Clone, Copy)]
struct Lazy<'a, T> { data: &'a [u8], p: PhantomData<T> }
struct It<'a, T> { a: Lazy<'a, T>, i: usize }
impl<'a, T: FromData> Iterator for It<'a, T> { type Item = T; fn next(&mut self) -> Option<T> { let r = T::parse(self.a.data.get(self.i..)?); self.i += 1; r } }
impl<'a, T: FromData> IntoIterator for Lazy<'a, T> { type Item = T; type IntoIter = It<'a, T>; fn into_iter(self) -> It<'a, T> { It { a: self, i: 0 } } }
enum Cs<'a> { A, F0(Lazy<'a, Sid>) }
impl Cs<'_> {
    fn find(&self, sid: Sid) -> Option<usize> {
        match *self {
            Cs::A => None,
            Cs::F0(ref array) => array.into_iter().position(|n| n == sid),
        }
    }
}
fn main() { let d = [3u8, 5, 7]; let c = Cs::F0(Lazy { data: &d, p: PhantomData }); println!("{:?} {:?}", c.find(Sid(5)), Cs::A.find(Sid(1))); }
