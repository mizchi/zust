// A method of several impls of one trait for one type that differ only in the trait's argument, whose result no later
// use decides (`src[0].as_() as f32`): in an instance of a generic fn, the impl the fn's bound names
// (`T: AsPrimitive<usize>`), as rustc's generic body has it (moxcms' RgbLinearizationStage)
pub trait AsPrimitive<T: 'static + Copy>: 'static + Copy {
    fn as_(self) -> T;
}
macro_rules! impl_as {
    ($src:ty => $($dst:ty),*) => { $(impl AsPrimitive<$dst> for $src { #[inline] fn as_(self) -> $dst { self as $dst } })* };
}
impl AsPrimitive<char> for u8 { fn as_(self) -> char { self as char } }
impl_as!(u8 => u8, u16, usize, f32);
impl_as!(u16 => u8, u16, usize, f32);
struct Stage<T> { scale: f32, t: T }
impl<T: Copy + AsPrimitive<usize>> Stage<T> {
    fn transform(&self, src: &[T], dst: &mut [f32]) {
        for (s, d) in src.iter().zip(dst.iter_mut()) {
            *d = s.as_() as f32 * self.scale;
        }
        let _ = self.t;
    }
}
fn lut<T: Copy + AsPrimitive<usize>>(table: &[u32], x: T) -> u32 {
    table[x.as_()]
}
fn main() {
    let s = Stage { scale: 0.5, t: 1u8 };
    let mut d = [0f32; 2];
    s.transform(&[7u8, 200], &mut d);
    let s2 = Stage { scale: 2.0, t: 1u16 };
    let mut e = [0f32; 2];
    s2.transform(&[9u16, 300], &mut e);
    println!("{:?} {:?} {} {}", d, e, lut(&[10, 20, 30], 2u8), lut(&[10, 20, 30], 1u16));
}
