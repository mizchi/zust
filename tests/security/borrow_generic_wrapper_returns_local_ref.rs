//! A lifetime-free generic struct still carries a loan through its type argument: `W(&x)` returned as `W<&u8>`
//! dangles (E0515), as `&x` does.
//@ pattern: a user struct without lifetime parameters whose fields are `&'static`, which carries no loan
//@ expect: reject
struct W<T>(T);
fn get(v: &[u8]) -> W<&u8> {
    let x = v[0];
    W(&x) //~ ERROR E0515
}
fn main() {
    println!("{}", *get(&[1]).0);
}
