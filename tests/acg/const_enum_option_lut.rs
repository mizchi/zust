#[derive(Copy, Clone, Debug)]
#[repr(u8)]
enum Flag {
    A = 1,
    B = 2,
}
#[derive(Copy, Clone, Debug)]
struct Bits(u16);
impl Bits {
    const fn none() -> Self {
        Self(0)
    }
    const fn with(self, b: Flag) -> Self {
        Self(self.0 | (1 << (b as u8)))
    }
    const fn contains(self, b: Flag) -> bool {
        (self.0 & (1 << (b as u8))) != 0
    }
    const fn new<const N: usize>(f: [Flag; N]) -> Self {
        let mut out = Self::none();
        let mut i = 0;
        while i < N {
            out = out.with(f[i]);
            i += 1;
        }
        out
    }
}
const BOTH: Bits = Bits::new([Flag::A, Flag::B]);
static LUT: [Option<Flag>; 4] = {
    let combinations: [Bits; 4] = [
        Bits::none(),
        Bits::new([Flag::B]),
        Bits::new([Flag::A]),
        BOTH,
    ];
    let mut lut: [Option<Flag>; 4] = [None; 4];
    let mut i = 0;
    while i < lut.len() {
        let x = combinations[i];
        let variant = match x {
            _ if x.contains(Flag::B) => Some(Flag::B),
            _ if x.contains(Flag::A) => Some(Flag::A),
            _ => None,
        };
        let index = (x.0 >> 1) as usize;
        lut[index] = variant;
        i += 1;
    }
    lut
};
fn main() {
    println!("{:?}", LUT);
}
