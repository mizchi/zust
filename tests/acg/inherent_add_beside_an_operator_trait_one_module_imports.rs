use std::ops;

pub struct AsciiSet {
    mask: [u32; 4],
}
impl AsciiSet {
    pub const fn add(&self, byte: u8) -> Self {
        let mut mask = self.mask;
        mask[byte as usize / 32] |= 1 << (byte as usize % 32);
        Self { mask }
    }
    pub const fn contains(&self, byte: u8) -> bool {
        self.mask[byte as usize / 32] & (1 << (byte as usize % 32)) != 0
    }
}
impl ops::Add for AsciiSet {
    type Output = Self;
    fn add(self, other: Self) -> Self {
        let mut mask = self.mask;
        for i in 0..4 {
            mask[i] |= other.mask[i];
        }
        Self { mask }
    }
}
pub const CONTROLS: &AsciiSet = &AsciiSet { mask: [!0_u32, 0, 0, 1 << (0x7F_u32 % 32)] };

const FRAGMENT: &AsciiSet = &CONTROLS.add(b' ').add(b'"').add(b';');

mod num {
    use std::ops::Add;
    pub(crate) trait Number: Add<Output = Self> + Copy {}
    impl Number for u64 {}
    pub(crate) fn twice<T: Number>(x: T) -> T { x.add(x) }
}

fn main() {
    println!("{}", num::twice(4u64));
    println!("{} {} {}", FRAGMENT.contains(b' '), FRAGMENT.contains(b';'), FRAGMENT.contains(b'a'));
    let both = AsciiSet { mask: [0; 4] }.add(b'a') + AsciiSet { mask: [0; 4] }.add(b'b');
    println!("{} {}", both.contains(b'a'), both.contains(b'b'));
}
