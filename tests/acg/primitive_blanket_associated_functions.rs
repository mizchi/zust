trait CastInto<T> { fn cast_into(self) -> T; }
impl CastInto<u64> for u32 { fn cast_into(self) -> u64 { self as u64 } }
trait CastFrom<T: Copy>: Copy { fn cast_from(value: T) -> Self; }
impl<T: Copy, U: CastInto<T> + Copy> CastFrom<U> for T {
    fn cast_from(value: U) -> Self { value.cast_into() }
}
trait FloatLike {
    type Int: Copy + CastInto<u64>;
    fn bits(self) -> Self::Int;
    fn converted(self) -> u64 where Self: Sized { u64::cast_from(self.bits()) }
}
impl FloatLike for f32 {
    type Int = u32;
    fn bits(self) -> u32 { self.to_bits() }
}
fn ordinary(value: u32) -> u64 { u64::cast_from(value) }
fn main() { println!("{} {}", ordinary(7), 9.0f32.converted()); }
