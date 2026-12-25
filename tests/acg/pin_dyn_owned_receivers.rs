use std::pin::Pin;
use std::rc::Rc;
use std::sync::Arc;

trait Run {
    fn by_box(self: Box<Self>) -> u32;
    fn by_rc(self: Rc<Self>) -> u32;
    fn by_arc(self: Arc<Self>) -> u32;
    fn by_pin_mut(self: Pin<&mut Self>) -> u32;
    fn by_pin_box(self: Pin<Box<Self>>) -> u32;
    fn by_pin_rc(self: Pin<Rc<Self>>) -> u32;
    fn by_pin_arc(self: Pin<Arc<Self>>) -> u32;
}

struct L(u32);

impl Run for L {
    fn by_box(self: Box<Self>) -> u32 { self.0 }
    fn by_rc(self: Rc<Self>) -> u32 { self.0 + 1 }
    fn by_arc(self: Arc<Self>) -> u32 { self.0 + 2 }
    fn by_pin_mut(self: Pin<&mut Self>) -> u32 { self.0 + 3 }
    fn by_pin_box(self: Pin<Box<Self>>) -> u32 { self.0 + 4 }
    fn by_pin_rc(self: Pin<Rc<Self>>) -> u32 { self.0 + 5 }
    fn by_pin_arc(self: Pin<Arc<Self>>) -> u32 { self.0 + 6 }
}

fn main() {
    let a: Box<dyn Run> = Box::new(L(10));
    let b: Rc<dyn Run> = Rc::new(L(10));
    let c: Arc<dyn Run> = Arc::new(L(10));
    let mut e: Pin<Box<dyn Run>> = Box::pin(L(10));
    let d = e.as_mut().by_pin_mut();
    println!("{} {} {} {} {}", a.by_box(), b.by_rc(), c.by_arc(), d, e.by_pin_box());
    let pin_rc: Pin<Rc<dyn Run>> = Rc::pin(L(10));
    let pin_arc: Pin<Arc<dyn Run>> = Arc::pin(L(10));
    println!("{} {}", pin_rc.by_pin_rc(), pin_arc.by_pin_arc());
}
