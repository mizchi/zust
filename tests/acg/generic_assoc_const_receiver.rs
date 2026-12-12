struct Ranged<const MIN: u32, const MAX: u32>(u32);
impl<const MIN: u32, const MAX: u32> Ranged<MIN, MAX> {
    const MIN: Self = Self(MIN);
    const MAX: Self = Self(MAX);
    const fn get(self) -> u32 { self.0 }
}
type Nanos = Ranged<0, 999_999_999>;
fn main() {
    let a = Nanos::MIN.get().cast_signed();
    let b: i32 = Nanos::MAX.get().cast_signed();
    assert_eq!(a, 0);
    assert_eq!(b, 999_999_999);
}
