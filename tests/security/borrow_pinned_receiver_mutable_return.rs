//! An elided result of `self: Pin<&mut Self>` borrows the pinned value.
//@ rule: borrow checking (the loans and moves that keep references valid)
//@ expect: reject
use std::pin::Pin;

struct Value(u32);

impl Value {
    fn get(self: Pin<&mut Self>) -> &u32 {
        &self.get_mut().0
    }
}

fn escape() -> &'static u32 {
    let mut local = Value(1);
    let result = Pin::new(&mut local).get();
    result //~ ERROR E0515
}

fn main() {
    let _ = escape();
}
