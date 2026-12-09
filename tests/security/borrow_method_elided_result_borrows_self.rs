//! A `&self` method whose result's region is elided borrows self (the reference), even beside a struct's own
//! lifetime (`fn first(&self) -> &u8` of `M<'a>`): moving what the reference points to while the result is used is
//! E0505.
//@ rule: borrow checking (the loans and moves that keep references valid)
//@ expect: reject
struct M<'a> {
    name: &'a [u8],
    own: Vec<u8>,
}
impl<'a> M<'a> {
    fn first(&self) -> &u8 {
        &self.own[0]
    }
}
fn main() {
    let v = vec![1u8, 2];
    let n = M { name: &v, own: vec![7] };
    let r = &n;
    let f = r.first();
    let moved = n; //~ ERROR E0505
    println!("{f} {}", moved.name.len());
}
