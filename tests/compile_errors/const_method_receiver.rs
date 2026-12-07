struct Source<const N: usize> { bytes: [u8; N] }
impl<const N: usize> Source<N> {
    const fn bytes(&self) -> [u8; N] { [7; N] }
}
const fn fail() -> u8 { panic!("bad receiver") }
static WRONG: [u8; 1] = (Source::<1> { bytes: [fail()] }).bytes();
fn main() { println!("{:?}", WRONG); }
