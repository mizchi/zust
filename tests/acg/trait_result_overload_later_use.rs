// A method of several impls of one trait for one type that differ only in the trait's argument (num-traits'
// `AsPrimitive<u8> for u32`, `AsPrimitive<f32> for u32`, ..): a later use of the result picks the impl, also in a
// generic fn's instances through its where clauses (moxcms' `let max_value = (..).as_(); .. dst[i] = max_value`)
pub trait AsPrimitive<T: 'static + Copy>: 'static + Copy {
    fn as_(self) -> T;
}
macro_rules! impl_as {
    ($src:ty => $($dst:ty),*) => { $(impl AsPrimitive<$dst> for $src { #[inline] fn as_(self) -> $dst { self as $dst } })* };
}
impl_as!(f32 => u8, u16, f32, f64);
impl_as!(u8 => u8, u16, f32, f64);
impl_as!(u16 => u8, u16, f32, f64);
impl_as!(u32 => u8, u16, f32, f64);
fn store<T: Copy + 'static + AsPrimitive<f32>>(dst: &mut [T], x: f32)
where
    f32: AsPrimitive<T>,
    u32: AsPrimitive<T>,
{
    let max_value = ((1u32 << 8) - 1u32).as_();
    dst[0] = x.as_();
    let y: f32 = dst[0].as_();
    dst[1] = (y * 2.0).as_();
    dst[2] = max_value;
}
fn main() {
    let mut a = [0u8; 3];
    store(&mut a, 3.7);
    let mut b = [0f32; 3];
    store(&mut b, 3.7);
    let mut c = [0u16; 3];
    store(&mut c, 300.2);
    let m = 255u32.as_();
    let mut d = [0u8; 2];
    d[0] = m;
    let n = 7u32.as_();
    let e: Vec<u16> = vec![n];
    let f = 9u32.as_();
    let g: f64 = f;
    println!("{:?} {:?} {:?} {:?} {:?} {}", a, b, c, d, e, g / 2.0);
}
