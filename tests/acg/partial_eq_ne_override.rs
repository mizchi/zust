#![allow(clippy::partialeq_ne_impl)]
#[derive(Clone, Copy)]
struct A(i32);
impl PartialEq for A {
    fn eq(&self, o: &A) -> bool {
        self.0 == o.0
    }
    fn ne(&self, _: &A) -> bool {
        true
    }
}
fn main() {
    let x = A(1);
    println!("{} {}", x != x, x == x);
}
