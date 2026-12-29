#[derive(Clone, Copy)]
enum Flag {
    A,
    B,
    C,
}
impl Flag {
    const VALUES: [Self; 3] = [Self::A, Self::B, Self::C];
}
#[derive(Clone, Copy)]
struct Bits(u16);
impl Bits {
    const fn empty() -> Self {
        Self(0)
    }
    const fn insert(self, k: Flag) -> Self {
        Self(self.0 | (1 << (k as u8)))
    }
    const fn contains(self, k: Flag) -> bool {
        (self.0 & (1 << (k as u8))) != 0
    }
    const fn new<const N: usize>(values: [Flag; N]) -> Self {
        let mut out = Self::empty();
        let mut i = 0;
        while i < N {
            out = out.insert(values[i]);
            i += 1;
        }
        out
    }
}
const fn compute(k: Flag) -> Bits {
    match k {
        Flag::A | Flag::B => Bits::new([Flag::A, Flag::B]),
        Flag::C => Bits::new([Flag::C]),
    }
}
static T: [Bits; Flag::VALUES.len()] = {
    let mut out = [Bits::empty(); Flag::VALUES.len()];
    let mut i = 0;
    while i < out.len() {
        let k = Flag::VALUES[i];
        let set = compute(k);
        assert!(set.contains(k));
        out[k as usize] = set;
        i += 1;
    }
    out
};
fn main() {
    println!("{} {} {}", T[0].0, T[1].0, T[2].0);
}
