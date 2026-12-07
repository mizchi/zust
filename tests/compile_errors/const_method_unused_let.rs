struct Source<const N: usize> { bytes: [u8; N] }
impl<const N: usize> Source<N> {
    const fn bytes(&self) -> [u8; N] {
        let _unused: u8 = 1 / self.bytes[0];
        self.bytes
    }
}
static WRONG: [u8; 1] = (Source::<1> { bytes: [0] }).bytes();
fn main() { println!("{:?}", WRONG); }
