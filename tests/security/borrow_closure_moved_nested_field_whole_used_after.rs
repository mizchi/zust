//! The whole of a struct used after a closure moved a nested field of it (`s.a.x`): a partial move (E0382).
//@ rule: borrow checking (the loans and moves that keep references valid)
//@ expect: reject
struct A { x: String, n: i32 }
struct S { a: A }
fn take(s: String) -> usize { s.len() }
fn eat(_s: S) {}
fn main() {
    let s = S { a: A { x: "a".to_string(), n: 1 } };
    let f = || take(s.a.x);
    println!("{}", f());
    eat(s); //~ ERROR E0382
}
