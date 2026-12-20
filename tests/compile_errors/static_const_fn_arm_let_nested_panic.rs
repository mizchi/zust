#[derive(Clone, Copy, Debug)]
pub struct ArrayStr<const N: usize> { len: u8, bytes: [u8; N] }
impl<const N: usize> ArrayStr<N> {
    pub const fn new(s: &str) -> Option<ArrayStr<N>> {
        if s.len() > N { return None; }
        let mut bytes = [0; N];
        let mut i = 0;
        while i < s.len() { bytes[i] = s.as_bytes()[i]; i += 1; }
        Some(ArrayStr { len: s.len() as u8, bytes })
    }
}
const fn country(code: &str) -> ArrayStr<2> {
    match ArrayStr::new(code) {
        Some(country) => country,
        None => { let _unused: [(); 1] = [panic!("invalid country code")]; ArrayStr { len: 0, bytes: [0; 2] } }
    }
}
static C: ArrayStr<2> = country("CIV");
fn main() { println!("{:?}", C); }
