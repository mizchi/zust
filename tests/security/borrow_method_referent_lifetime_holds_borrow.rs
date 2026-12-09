//! A `&self` method whose result has the referent's lifetime (`fn get(&self) -> &'a [u8]` of `M<'a>`) gives a result
//! that holds what the referent borrows (not the reference's own loan, which object's `member.data(data)` lets go):
//! pushing to the borrowed Vec while the result is used is E0502.
//@ rule: borrow checking (the loans and moves that keep references valid)
//@ expect: reject
struct M<'a> {
    name: &'a [u8],
}
impl<'a> M<'a> {
    fn get(&self) -> &'a [u8] {
        self.name
    }
}
fn main() {
    let mut v = vec![1u8, 2];
    let n = M { name: &v };
    let r = &n;
    let g = r.get();
    v.push(3); //~ ERROR E0502
    println!("{g:?}");
}
