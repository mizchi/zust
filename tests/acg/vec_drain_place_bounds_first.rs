// `self.bytes.drain(..self.len() - len)`: the bounds are evaluated before the place is borrowed (regex-syntax's
// `keep_last_bytes`)
struct Lit {
    bytes: Vec<u8>,
}
impl Lit {
    fn len(&self) -> usize { self.bytes.len() }
    fn keep_last_bytes(&mut self, len: usize) {
        if len >= self.len() {
            return;
        }
        self.bytes.drain(..self.len() - len);
    }
    fn drop_first(&mut self, k: usize) -> Vec<u8> {
        self.bytes.drain(self.len() - self.len() + k - 1..=k).collect()
    }
}
fn main() {
    let mut l = Lit { bytes: vec![1, 2, 3, 4, 5] };
    l.keep_last_bytes(3);
    println!("{:?}", l.bytes);
    println!("{:?} {:?}", l.drop_first(1), l.bytes);
}
