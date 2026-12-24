pub trait Numeric: Sized {
    type Bytes;
    fn to_be_bytes(self) -> Self::Bytes;
    fn from_le_bytes(bytes: Self::Bytes) -> Self;
}
macro_rules! imp {
    ($($t:ty),+) => { $(
        impl Numeric for $t {
            type Bytes = [u8; core::mem::size_of::<Self>()];
            fn to_be_bytes(self) -> Self::Bytes { <$t>::to_be_bytes(self) }
            fn from_le_bytes(bytes: Self::Bytes) -> Self { <$t>::from_le_bytes(bytes) }
        }
    )+ };
}
imp!(u8, u16, u32, i64, f32);
fn show<N: Numeric>(n: N) -> N::Bytes { n.to_be_bytes() }
fn main() {
    println!("{:?} {:?} {:?}", show(7u8), show(0x1234u16), show(1u32));
    println!("{:?} {}", show(-2i64), <u16 as Numeric>::from_le_bytes([1, 2]));
    let b: <f32 as Numeric>::Bytes = 1.5f32.to_be_bytes();
    println!("{:?} {}", b, std::mem::size_of::<<u32 as Numeric>::Bytes>());
}
