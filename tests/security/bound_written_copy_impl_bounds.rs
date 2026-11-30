//! A written `Copy` impl holds by its own bounds: `impl<T: Copy> Copy for W<T>` is not `W<String>`'s (E0277), as an
//! `impl<T: ?Sized> Copy for Unique<T>` is `Unique<str>`'s
//@ rule: trait bounds (a generic fn's bounds hold of the types it is called with)
//@ expect: reject
#[derive(Clone)]
pub struct W<T> {
    v: T,
}

impl<T: Copy> Copy for W<T> {}

fn need<C: Copy>(c: C) -> C {
    c
}

fn main() {
    let w = W { v: String::new() };
    let x = need(w); //~ ERROR E0277
    println!("{}", x.v.len());
}
