// #477 review: a blanket impl's `&self` method of a number a Deref reached borrows the receiver
use std::ops::Deref;
trait Ext { fn loan(&self) -> &Self { self } }
impl<T: Copy> Ext for T {}
struct W(u8);
impl Deref for W { type Target = u8; fn deref(&self) -> &u8 { &self.0 } }
fn main() {
    let mut w = W(1);
    let r = w.loan();
    w = W(2);
    println!("{} {}", r, w.0);
}
