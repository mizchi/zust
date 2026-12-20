//! A closure that moves a field out of a nested struct that implements Drop (`s.a.x`, `A: Drop`) (E0509).
//@ rule: borrow checking (the loans and moves that keep references valid)
//@ expect: reject
struct A { x: String, n: i32 }
impl Drop for A { fn drop(&mut self) {} }
struct S { a: A }
fn take(s: String) -> usize { s.len() }
fn main() {
    let s = S { a: A { x: "a".to_string(), n: 1 } };
    let f = || take(s.a.x); //~ ERROR E0509
    println!("{}", f());
}
