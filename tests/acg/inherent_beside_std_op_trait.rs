// A method call takes an inherent method before a std operator trait's of the name, which std's prelude does not
// bring in scope (url's percent-encoding sets: `CONTROLS.add(b' ')` beside `impl ops::Add for AsciiSet`); the
// operator itself is the trait's
use std::ops;
#[derive(Debug, Clone, Copy)]
pub struct AsciiSet { mask: [u32; 4] }
impl AsciiSet {
    pub const EMPTY: Self = Self { mask: [0; 4] };
    pub const fn add(&self, byte: u8) -> Self {
        let mut mask = self.mask;
        mask[byte as usize / 32] |= 1 << (byte as usize % 32);
        Self { mask }
    }
    pub const fn union(&self, other: Self) -> Self {
        Self { mask: [self.mask[0] | other.mask[0], self.mask[1] | other.mask[1], self.mask[2] | other.mask[2], self.mask[3] | other.mask[3]] }
    }
}
impl ops::Add for AsciiSet {
    type Output = Self;
    fn add(self, other: Self) -> Self { self.union(other) }
}
impl ops::AddAssign<u8> for AsciiSet {
    fn add_assign(&mut self, byte: u8) { *self = self.add(byte); }
}
pub const CONTROLS: &AsciiSet = &AsciiSet { mask: [!0u32, 0, 0, 1 << 31] };
const FRAGMENT: &AsciiSet = &CONTROLS.add(b' ').add(b'"');
const QUERY: &AsciiSet = &FRAGMENT.add(b'#');
fn main() {
    let x = CONTROLS.add(b'a');
    let y = *QUERY + AsciiSet::EMPTY.add(b'z');
    let mut z = AsciiSet::EMPTY;
    z += b'A';
    println!("{:?} {:?} {:?} {:?}", FRAGMENT, x, y, z);
}
