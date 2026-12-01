#![allow(dead_code)]
enum A { X = B::X as isize }
struct Wrapper(A);
enum B { X = 7 }
enum Outer { V(W2) }
struct W2(Inner);
enum Inner { X = Later::X as isize, Y }
enum Later { X = 7 }
fn main() {
    let w = Wrapper(A::X);
    let o = Outer::V(W2(Inner::Y));
    let Outer::V(W2(i)) = o;
    println!("{} {}", w.0 as isize, i as isize);
}
