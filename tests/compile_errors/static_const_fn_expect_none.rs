#[derive(Clone, Copy, Debug)]
pub struct ArrayStr<const N: usize> { len: u8, bytes: [u8; N] }
impl<const N: usize> ArrayStr<N> {
    pub const fn new(s: &str) -> Option<ArrayStr<N>> {
        if s.len() > N {
            return None;
        }
        let mut bytes = [0; N];
        let mut i = 0;
        while i < s.len() {
            bytes[i] = s.as_bytes()[i];
            i += 1;
        }
        Some(ArrayStr { len: s.len() as u8, bytes })
    }
}
#[derive(Debug)]
pub struct SmallStr<const N: usize> { array: ArrayStr<N> }
impl<const N: usize> SmallStr<N> {
    pub const fn array(s: &str) -> SmallStr<N> {
        let array = ArrayStr::new(s).expect("string too big");
        SmallStr { array }
    }
}
static TOO_BIG: SmallStr<2> = SmallStr::array("UTC");
fn main() { println!("{:?}", TOO_BIG); }
