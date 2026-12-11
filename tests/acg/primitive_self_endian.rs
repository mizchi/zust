trait Decode {
    fn decode() -> Self;
}

impl Decode for u16 {
    fn decode() -> Self {
        Self::from_be_bytes([0x12, 0x34])
    }
}

impl Decode for f32 {
    fn decode() -> Self {
        Self::from_le_bytes([0, 0, 0xc0, 0x3f])
    }
}

impl Decode for u32 {
    fn decode() -> Self {
        let decode: fn([u8; 4]) -> Self = Self::from_ne_bytes;
        decode([9, 0, 0, 0])
    }
}

fn main() {
    assert_eq!(u16::decode(), 0x1234);
    assert_eq!(f32::decode(), 1.5);
    assert_eq!(u32::decode(), 9);
}
