// A result-overloaded trait method in a generic fn's instance takes the impl a bound on the receiver's own type
// parameter names: not a bound of another parameter's (`U: AsPrimitive<u8>` for `x: T`), and by the associated type
// the bound binds where the trait's method returns it (`T: Conv<u8, Output = i32>`)
pub trait AsPrimitive<T: 'static + Copy>: 'static + Copy {
    fn as_(self) -> T;
}
impl AsPrimitive<usize> for u16 { fn as_(self) -> usize { self as usize } }
impl AsPrimitive<u8> for u16 { fn as_(self) -> u8 { self as u8 } }
impl AsPrimitive<usize> for u32 { fn as_(self) -> usize { self as usize } }
impl AsPrimitive<u8> for u32 { fn as_(self) -> u8 { self as u8 } }
pub trait Wide: AsPrimitive<usize> {}
impl Wide for u16 {}
fn cv<T: Wide, U: AsPrimitive<u8>>(x: T, _: U) -> f32 {
    let y = x.as_();
    y as f32
}
pub trait Conv<A> {
    type Output;
    fn conv(self) -> Self::Output;
}
impl Conv<u16> for u32 { type Output = u8; fn conv(self) -> u8 { self as u8 } }
impl Conv<u8> for u32 { type Output = i32; fn conv(self) -> i32 { self as i32 + 1000 } }
fn g<T: Conv<u8, Output = i32>>(x: T) -> f32 {
    x.conv() as f32
}
fn main() {
    println!("{} {}", cv(300u16, 1u32), g(300u32));
}
