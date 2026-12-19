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
const fn country(code: &str) -> ArrayStr<2> {
    match ArrayStr::new(code) {
        Some(country) => country,
        None => panic!("invalid country code"),
    }
}
#[derive(Debug)]
struct Loc { country: ArrayStr<2>, latitude: f64 }
static M: &[(&str, Loc)] = &[("Africa/Abidjan", Loc { country: country("CI"), latitude: 5.3 }), ("Nowhere", Loc { country: country("XYZ"), latitude: 0.0 })];
fn main() { println!("{:?}", M); }
