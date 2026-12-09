//! A shared reference copied out of a field of what a shared reference points to holds what that field borrows (not
//! the outer reference's loan, which object's `file.names = member.name` lets go): writing the borrowed local while
//! the copy is used is E0506.
//@ rule: borrow checking (the loans and moves that keep references valid)
//@ expect: reject
struct W<'a> {
    r: &'a u8,
}
fn main() {
    let mut x = 1u8;
    let w = W { r: &x };
    let m = &w;
    let k = m.r;
    x = 2; //~ ERROR E0506
    println!("{k}");
}
