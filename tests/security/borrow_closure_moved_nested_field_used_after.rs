//! A nested field a closure moved (`s.a.x`) used after the closure ran (E0382).
//@ rule: borrow checking (the loans and moves that keep references valid)
//@ expect: reject
struct A { x: String, n: i32 }
struct S { a: A }
fn take(s: String) -> usize { s.len() }
fn main() {
    let s = S { a: A { x: "a".to_string(), n: 1 } };
    let f = || take(s.a.x);
    println!("{}", f());
    println!("{}", s.a.x); //~ ERROR E0382
}
