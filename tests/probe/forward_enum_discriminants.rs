#[repr(u8)]
enum Byte {
    First = Self::Middle as u8 + Self::Middle as u8,
    Middle = Byte::Trailing as u8 + 3,
    Literal = 10,
    Trailing,
    Back = Self::Literal as u8 - 1,
}

#[repr(i64)]
enum Signed {
    First = Self::Later as i64 - 3,
    Later = -7,
    Implicit,
}

fn main() {
    assert_eq!(Byte::First as u8, 28);
    assert_eq!(Byte::Middle as u8, 14);
    assert_eq!(Byte::Trailing as u8, 11);
    assert_eq!(Byte::Back as u8, 9);
    assert_eq!(Signed::First as i64, -10);
    assert_eq!(Signed::Implicit as i64, -6);
}
