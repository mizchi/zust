// A trait method of `impl Tr for &'a [T]` called on a Vec, `self.attrs.outer()` (syn's FilterAttrs): through the Vec's
// deref to the slice
use std::iter;
use std::slice;
pub struct Attr {
    pub outer: bool,
    pub n: u8,
}
trait FilterAttrs<'a> {
    type Ret: Iterator<Item = &'a Attr>;
    fn outer(self) -> Self::Ret;
}
impl<'a> FilterAttrs<'a> for &'a [Attr] {
    type Ret = iter::Filter<slice::Iter<'a, Attr>, fn(&&Attr) -> bool>;
    fn outer(self) -> Self::Ret {
        fn is_outer(a: &&Attr) -> bool {
            a.outer
        }
        self.iter().filter(is_outer)
    }
}
struct S {
    attrs: Vec<Attr>,
}
impl S {
    fn sum(&self) -> u32 {
        self.attrs.outer().map(|a| a.n as u32).sum()
    }
}
fn main() {
    let s = S { attrs: vec![Attr { outer: true, n: 1 }, Attr { outer: false, n: 2 }, Attr { outer: true, n: 4 }] };
    println!("{}", s.sum());
}
