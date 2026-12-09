// A method's tuple result whose last field `&'d [u8]` names a region the receiver does not (twox-hash's
// `Buffer::extend`): that field holds the argument's borrow, not the receiver's, so the receiver is usable again
struct Buf { b: [u64; 4], n: usize }
struct Acc { a: u64 }
impl Buf {
    fn extend<'d>(&mut self, data: &'d [u8]) -> (Option<&[u64; 4]>, &'d [u8]) {
        if data.len() >= 2 { self.n += 1; (Some(&self.b), &data[2..]) } else { (None, data) }
    }
    fn set(&mut self, data: &[u8]) { self.n = data.len(); }
}
impl Acc {
    fn write(&mut self, l: [u64; 4]) { self.a += l[0]; }
    fn write_many<'d>(&mut self, data: &'d [u8]) -> &'d [u8] { self.a += 1; &data[1..] }
}
struct H { buffer: Buf, acc: Acc }
impl H {
    fn write(&mut self, data: &[u8]) {
        let (buffered, data) = self.buffer.extend(data);
        if let Some(&lanes) = buffered { self.acc.write(lanes); }
        let data = self.acc.write_many(data);
        self.buffer.set(data);
    }
}
fn main() {
    let mut h = H { buffer: Buf { b: [1, 2, 3, 4], n: 0 }, acc: Acc { a: 0 } };
    h.write(&[1, 2, 3, 4, 5]);
    println!("{} {}", h.acc.a, h.buffer.n);
}
