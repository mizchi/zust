const MIN: i64 = -3;
struct Range<const MIN: u8>(u8);

impl<const MIN: u8> Range<MIN> {
    const BOUND: Self = Self::new::<MIN>();

    const fn new<const N: u8>() -> Self {
        Self(N)
    }
}

fn main() {
    assert_eq!(MIN, -3);
    assert_eq!(Range::<1>::BOUND.0, 1);
}
