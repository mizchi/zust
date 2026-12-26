//! A call that stores into a `&mut` argument what another argument's referent holds (`fn push<'a>(q: &mut Vec<&'a
//! u8>, m: &M<'a>)`), given a reference local (`for m in &ms`): the Vec holds what the referent borrows (not the loan
//! of `ms` the reference is, which pest's `push_node(&mut queue, self.input, node)` lets go). Writing the borrowed
//! local while the Vec is used is E0506.
//@ rule: borrow checking (the loans and moves that keep references valid)
//@ expect: reject
struct M<'a> {
    r: &'a u8,
}
fn push<'a>(q: &mut Vec<&'a u8>, m: &M<'a>) {
    q.push(m.r);
}
fn main() {
    let mut x = 1u8;
    let ms = vec![M { r: &x }];
    let mut q = Vec::new();
    for m in &ms {
        push(&mut q, m);
    }
    drop(ms);
    x = 2; //~ ERROR E0506
    println!("{q:?}");
}
