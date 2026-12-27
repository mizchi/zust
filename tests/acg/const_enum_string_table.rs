#[derive(Copy, Clone)]
#[repr(u8)]
enum Mode {
    A = 0,
    Elm = 1,
    Long = 2,
}
impl Mode {
    const VARIANTS: [Self; 3] = [Self::A, Self::Long, Self::Elm];
    const fn word(self) -> &'static str {
        match self {
            Self::A | Self::Elm => "hi",
            Self::Long => "日語",
        }
    }
}
static LENGTHS: [u8; Mode::VARIANTS.len()] = {
    let mut result = [0; Mode::VARIANTS.len()];
    let mut i = 0;
    while i < Mode::VARIANTS.len() {
        let kind = Mode::VARIANTS[i];
        let len = kind.word().len() as u8;
        result[kind as usize] = len;
        i += 1;
    }
    result
};
const SIZE: usize = Mode::Long.word().len();
fn main() {
    println!("{:?} {}", LENGTHS, SIZE);
}
