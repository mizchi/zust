// #477 review, round 2: the receiver's loan of a blanket impl's `&self` method that a Deref reached lasts while the
// arguments are evaluated
use std::ops::Deref;
struct W(Box<u8>);
impl Deref for W {
    type Target = u8;
    fn deref(&self) -> &u8 { &self.0 }
}
trait Ext {
    fn read(&self, _: ()) -> Self;
}
impl<T: Copy> Ext for T {
    fn read(&self, _: ()) -> Self { *self }
}
fn main() {
    let w = W(Box::new(1));
    let r = w.read({ drop(w); });
    println!("{}", r);
}
