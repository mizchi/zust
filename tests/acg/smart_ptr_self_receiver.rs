use std::sync::Arc;
use std::rc::Rc;
struct M(u8);
impl M {
    fn own(self: Arc<Self>) -> u8 { self.0 + 1 }
    fn rc(self: Rc<Self>) -> u8 { self.0 + 2 }
    fn bx(self: Box<Self>) -> u8 { self.0 + 3 }
}
fn c(m: Arc<M>) -> u8 { m.own() }
fn d(m: Rc<M>) -> u8 { m.rc() }
fn e(m: Box<M>) -> u8 { m.bx() }
fn main() { println!("{} {} {}", c(Arc::new(M(1))), d(Rc::new(M(1))), e(Box::new(M(1)))); }
