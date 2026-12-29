trait ILog: Sized {
    fn ilog(self) -> usize;
}
impl ILog for u32 {
    fn ilog(self) -> usize {
        (u32::BITS - self.leading_zeros()) as usize
    }
}
fn main() {
    let y: u32 = 8;
    println!("{}", y.ilog());
}
