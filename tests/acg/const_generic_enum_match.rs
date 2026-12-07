struct Bytes<const N: usize>([u8; N]);

impl<const N: usize> Bytes<N> {
    const fn from_marker(marker: u8) -> Option<Self> {
        let mut bytes = [0u8; N];
        let mut index = 0;
        while index < N {
            if marker == 0 {
                return None;
            }
            bytes[index] = marker + index as u8;
            index += 1;
        }
        if marker != 0 {
            Some(Self(bytes))
        } else {
            None
        }
    }
}

struct Code(Bytes<3>);

const fn parse(marker: u8) -> Option<Code> {
    match Bytes::from_marker(marker) {
        Some(bytes) => Some(Code(bytes)),
        Option::None => None,
    }
}

static GOOD: Code = match parse(7) {
    Some(code) => code,
    Option::None => Code(Bytes([0; 3])),
};
static BAD: Code = match parse(0) {
    Some(code) => code,
    Option::None => Code(Bytes([0; 3])),
};

fn main() {
    println!("{:?}", GOOD.0.0);
    println!("{:?}", BAD.0.0);
}
