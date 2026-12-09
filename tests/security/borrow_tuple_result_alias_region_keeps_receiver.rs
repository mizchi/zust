//! A method's tuple result whose last field is written through a lifetime alias (`&'a Byte<'d>` with
//! `type Byte<'d> = u8`): its last written region is the alias's `'d`, not the reference's `'a`, which is the
//! receiver's. The field keeps the receiver borrowed.
//@ rule: borrow checking (the loans and moves that keep references valid)
//@ expect: reject
type Byte<'d> = u8;
struct S { n: u8 }
impl S {
    fn pair<'a, 'd>(&'a mut self, _: &'d u8) -> (u8, &'a Byte<'d>) { (0, &self.n) }
}
fn main() {
    let x = 1u8;
    let mut s = S { n: 2 };
    let (_, r) = s.pair(&x);
    s.n = 3; //~ ERROR
    println!("{}", r);
}
