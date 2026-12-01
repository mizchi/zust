// #477 review, round 3: a blanket impl's `&self` method that a Deref reached, of a temporary receiver, borrows
// the temporary (E0716)
use std::ops::Deref;
struct W(Box<u8>);
impl Deref for W {
    type Target = u8;
    fn deref(&self) -> &u8 { &self.0 }
}
trait Ext {
    fn loan(&self) -> &Self { self }
}
impl<T: Copy> Ext for T {}
fn main() {
    let r = W(Box::new(1)).loan();
    println!("{}", r);
}
