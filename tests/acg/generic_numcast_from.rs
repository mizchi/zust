// A generic fn's `T::from(x)` with `T: PrimInt` (supertrait NumCast, whose `from` gives an Option) and no From
// bound: NumCast's fn, not std's widening From (num-bigint's shift.rs)
trait ToPrim { fn to_u8(&self) -> Option<u8>; fn to_u64(&self) -> Option<u64>; }
trait NumCast: Sized + ToPrim { fn from<T: ToPrim>(n: T) -> Option<Self>; }
trait PrimInt: Sized + Copy + NumCast + std::ops::Div<Output = Self> + std::ops::Rem<Output = Self> {}
impl ToPrim for u8 { fn to_u8(&self) -> Option<u8> { Some(*self) } fn to_u64(&self) -> Option<u64> { Some(*self as u64) } }
impl ToPrim for u32 { fn to_u8(&self) -> Option<u8> { u8::try_from(*self).ok() } fn to_u64(&self) -> Option<u64> { Some(*self as u64) } }
impl NumCast for u32 { fn from<T: ToPrim>(n: T) -> Option<u32> { n.to_u64().and_then(|v| u32::try_from(v).ok()) } }
impl NumCast for u8 { fn from<T: ToPrim>(n: T) -> Option<u8> { n.to_u8() } }
impl PrimInt for u32 {}
impl PrimInt for u8 {}
const BITS: u8 = 64;
fn split<T: PrimInt>(shift: T) -> (u64, u8) {
    let bits = T::from(BITS).unwrap();
    ((shift / bits).to_u64().unwrap(), (shift % bits).to_u8().unwrap())
}
fn wide<U: From<u8>>(x: u8) -> U { U::from(x) }
fn main() {
    let w: u64 = wide(9);
    println!("{w}");
    println!("{:?} {:?}", split(200u32), split(70u8));
}
