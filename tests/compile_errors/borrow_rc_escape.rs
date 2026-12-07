use std::borrow::Borrow;
use std::rc::Rc;

fn invalid() -> &'static u8 {
    let ptr = Rc::new(7u8);
    ptr.borrow()
}

fn main() {
    println!("{}", invalid());
}
