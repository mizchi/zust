// A method's type parameter whose bound names the self type's lifetime may be stored in self: what its argument borrows
// must outlive the value (the closure case, whose bound names none, is tests/acg/closure_zst_captures_fn_param_store.rs)
struct P<'a> { v: Vec<&'a u8> }
impl<'a> P<'a> {
    fn put<S: Into<&'a u8>>(&mut self, s: S) { self.v.push(s.into()); }
}
fn main() {
    let mut p = P { v: vec![] };
    {
        let x = 1u8;
        p.put(&x);
    }
    println!("{}", p.v.len());
}
