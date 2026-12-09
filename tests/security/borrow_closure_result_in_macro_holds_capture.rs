//! A closure whose result is formed by a macro that names a capture (`|| vec![s.as_str()]`) holds the capture's loan:
//! the macro's arguments count as the value's parts.
//@ rule: borrow checking (the loans and moves that keep references valid)
//@ expect: reject
fn main() {
    let mut s = String::from("a");
    let f = || vec![s.as_str()];
    let r = f();
    s.push('x'); //~ ERROR E0502
    println!("{:?}", r);
}
