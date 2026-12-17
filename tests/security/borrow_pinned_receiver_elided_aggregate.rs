//! The lifetime omitted from a returned struct type can be elided to the pinned receiver.
//@ rule: borrow checking (the loans and moves that keep references valid)
//@ expect: reject
use std::pin::Pin;

struct View<'a>(&'a u32);
struct Value(u32);

impl Value {
    fn get(self: Pin<&Self>) -> View {
        View(&self.get_ref().0)
    }
}

fn escape() -> View<'static> {
    let local = Value(1);
    let result = Pin::new(&local).get();
    result //~ ERROR E0515
}

fn main() {
    let _ = escape();
}
