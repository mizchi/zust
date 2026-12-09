//! A method's tuple result: a field whose region is the receiver's (elided, `Option<&[u64; 4]>`) keeps the receiver
//! borrowed, and so does one whose named region the receiver also has (`&'d mut self`), even beside a field that
//! the receiver's loan does not flow into.
//@ rule: borrow checking (the loans and moves that keep references valid)
//@ expect: reject
struct Buf { b: [u64; 4], n: usize }
impl Buf {
    fn pair<'d>(&mut self, data: &'d [u8]) -> (Option<&[u64; 4]>, &'d [u8]) { self.n += 1; (Some(&self.b), &data[1..]) }
    fn pair2<'d>(&'d mut self, data: &'d [u8]) -> (u8, &'d [u8]) { self.n += 1; (1, &data[1..]) }
    fn set(&mut self, data: &[u8]) { self.n = data.len(); }
}
fn c(b: &mut Buf, data: &[u8]) {
    let (x, _d) = b.pair(data);
    b.set(data); //~ ERROR E0499
    println!("{:?}", x);
}
fn d(b: &mut Buf, data: &[u8]) {
    let (_x, d) = b.pair2(data);
    b.set(data); //~ ERROR E0499
    println!("{:?}", d);
}
fn main() {
    let mut b = Buf { b: [0; 4], n: 0 };
    c(&mut b, &[1, 2, 3]);
    d(&mut b, &[1, 2, 3]);
}
