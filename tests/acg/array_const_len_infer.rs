// an array whose length is a constant (`[0; SIZE]`, `[0; size_of::<u16>()]`) keeps its element's type link: the
// literal 0 is a u8 by the slice the array is coerced to (#259, bytes' `let mut buf = [0; SIZE];
// self.copy_to_slice(&mut buf); u16::from_be_bytes(buf)`)
trait Buf {
    fn copy_to_slice(&mut self, dst: &mut [u8]);
}
struct B(Vec<u8>);
impl Buf for B {
    fn copy_to_slice(&mut self, dst: &mut [u8]) {
        let n = dst.len();
        dst.copy_from_slice(&self.0[..n]);
    }
}
fn get_u16<T: Buf>(t: &mut T) -> u16 {
    const SIZE: usize = core::mem::size_of::<u16>();
    let mut buf = [0; SIZE];
    t.copy_to_slice(&mut buf);
    u16::from_be_bytes(buf)
}
fn get_u32<T: Buf>(t: &mut T) -> u32 {
    const SIZE: usize = 4;
    let mut buf = [0; SIZE];
    t.copy_to_slice(&mut buf);
    u32::from_le_bytes(buf)
}
fn main() {
    println!("{} {}", get_u16(&mut B(vec![1, 2])), get_u32(&mut B(vec![1, 0, 0, 0])));
}
