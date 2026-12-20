//! A closure that moves a nested field (`s.a.x`, edition 2021 captures) while the field is borrowed (E0505).
//@ rule: borrow checking (the loans and moves that keep references valid)
//@ expect: reject
struct A { x: String, n: i32 }
struct S { a: A }
fn take(s: String) -> usize { s.len() }
fn main() {
    let s = S { a: A { x: "a".to_string(), n: 1 } };
    let r = &s.a.x;
    let f = || take(s.a.x); //~ ERROR E0505
    println!("{} {}", r, f());
}
