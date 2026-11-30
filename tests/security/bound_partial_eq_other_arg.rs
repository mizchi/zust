//! `T: PartialEq<u16>` is met by `impl PartialEq<u16> for T` only: an impl of `PartialEq<u8>` does not meet it (E0277)
//@ rule: trait bounds (a generic fn's bounds hold of the types it is called with)
//@ expect: reject
struct A(u8);

impl PartialEq<u8> for A {
    fn eq(&self, o: &u8) -> bool {
        self.0 == *o
    }
}

fn fixed<T: PartialEq<u16>>(a: &T, b: &u16) -> bool {
    a == b
}

fn main() {
    println!("{}", fixed(&A(1), &1u16)); //~ ERROR E0277
}
