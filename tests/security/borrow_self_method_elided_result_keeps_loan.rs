//! A `&self` / `&mut self` method whose result has the receiver's (elided) region keeps the receiver's loan: through
//! a local `&mut` reference (`r.cur()`), and in `opt.as_ref().map(|x| x.own())`, unlike a method whose result names
//! only the lifetime of what self points to.
//@ rule: borrow checking (the loans and moves that keep references valid)
//@ expect: reject
pub struct Table<'data> { data: &'data [u8], own: u8 }
impl<'data> Table<'data> {
    pub fn own(&self) -> &u8 { &self.own }
}
pub struct OpIter<'data> { data: &'data [u8], n: u8 }
impl<'data> OpIter<'data> {
    fn cur(&mut self) -> &mut u8 { &mut self.n }
}
fn a<'d>(d: &'d [u8]) -> Option<&'d u8> {
    let t = Some(Table { data: d, own: 1 });
    t.as_ref().map(|x| x.own()) //~ ERROR E0515
}
fn b<'d>(d: &'d [u8]) -> u8 {
    let mut it = OpIter { data: d, n: 0 };
    let r = &mut it;
    let c = r.cur();
    it.n = 2; //~ ERROR
    *c
}
fn main() {
    let d = [1u8];
    println!("{:?} {}", a(&d), b(&d));
}
