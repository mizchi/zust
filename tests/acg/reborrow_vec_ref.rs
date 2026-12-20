extern crate alloc;
trait Buffer {
    fn clear(&mut self);
}
impl Buffer for &mut Vec<u8> {
    fn clear(&mut self) {
        unsafe { alloc::vec::Vec::set_len(self, 0) }
    }
}
fn main() {
    let mut v = vec![1u8];
    Buffer::clear(&mut &mut v);
    println!("{}", v.len());
}
