//! Returning the call directly still keeps the pin's named lifetime.
//@ rule: borrow checking (the loans and moves that keep references valid)
//@ expect: reject
use std::pin::Pin;

struct Value(u32);

impl Value {
    fn get<'p>(self: Pin<&'p mut Self>) -> &'p u32 {
        &self.get_mut().0
    }
}

fn escape() -> &'static u32 {
    let mut local = Value(1);
    Pin::new(&mut local).get() //~ ERROR E0515
}

fn main() {
    let _ = escape();
}
