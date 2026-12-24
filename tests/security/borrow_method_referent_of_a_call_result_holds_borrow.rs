//! A `&self` method whose result has the referent's lifetime (`fn get(&self) -> &'a [u8]` of `M<'a>`), called on a
//! reference a call gave (`ms.last().unwrap().get()`), gives a result that holds what the referent borrows (not the
//! loan of `ms` that reference is, which pest's `stack.peek().expect(..).as_borrowed_or_rc()` lets go): pushing to
//! the borrowed Vec while the result is used is E0502.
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
    let ms = vec![M { name: &v }];
    let g = ms.last().unwrap().get();
    drop(ms);
    v.push(3); //~ ERROR E0502
    println!("{g:?}");
}
