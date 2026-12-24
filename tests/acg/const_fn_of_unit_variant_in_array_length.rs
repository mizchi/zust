#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    A128,
    A192,
    A256,
}
impl Mode {
    pub const fn salt_length(&self) -> usize {
        self.key_length() / 2
    }
    pub const fn key_length(&self) -> usize {
        match self {
            Self::A128 => 16,
            Self::A192 => 24,
            Self::A256 => 32,
        }
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Salt {
    A128([u8; Mode::A128.salt_length()]),
    A192([u8; Mode::A192.salt_length()]),
    A256([u8; Mode::A256.salt_length()]),
}
struct Keys {
    k: [u8; Mode::A256.key_length()],
}
fn main() {
    let s = Salt::A192([1; 12]);
    let k = Keys { k: [0; 32] };
    if let Salt::A192(b) = s {
        println!("{} {} {:?}", b.len(), k.k.len(), Salt::A128([2; 8]));
    }
    const N: usize = Mode::A128.salt_length() + Mode::A256.key_length();
    println!("{N}");
}
