//! An elided result keeps a mutable pin's loan live across an assignment.
//@ rule: borrow checking (the loans and moves that keep references valid)
//@ expect: reject
use std::pin::Pin;

struct Value(u32);

impl Value {
    fn get(self: Pin<&mut Self>) -> &u32 {
        &self.get_mut().0
    }
}

fn main() {
    let mut local = Value(1);
    let result = Pin::new(&mut local).get();
    local = Value(2); //~ ERROR E0506
    println!("{result} {}", local.0);
}
