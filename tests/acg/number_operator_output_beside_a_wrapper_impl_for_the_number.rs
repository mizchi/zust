// exr's `Vec2<T>` operators (`impl<T: Add<T>> Add<Self> for Vec2<T> { type Output = Vec2<T::Output>; }`) used with
// `T = i32` and `T = usize`, beside zerocopy-like impls for those numbers with other arguments
// (`impl<O> Add<I32<O>> for i32 { type Output = I32<O>; }`). `<i32 as Add<i32>>::Output` is std's, i32: not one of
// the wrapper's
use std::ops::{Add, Sub, Div};
use std::marker::PhantomData;
pub trait ByteOrder {}
#[derive(Clone, Copy, Debug)]
pub struct BE;
impl ByteOrder for BE {}
macro_rules! ops {
    ($name:ident, $native:ident, $tr:ident, $m:ident, $op:tt) => {
        impl<O: ByteOrder> std::ops::$tr<$name<O>> for $name<O> {
            type Output = $name<O>;
            fn $m(self, r: $name<O>) -> $name<O> { $name(self.0 $op r.0, PhantomData) }
        }
        impl<O: ByteOrder> std::ops::$tr<$name<O>> for $native {
            type Output = $name<O>;
            fn $m(self, r: $name<O>) -> $name<O> { $name(self $op r.0, PhantomData) }
        }
        impl<O: ByteOrder> std::ops::$tr<$native> for $name<O> {
            type Output = $name<O>;
            fn $m(self, r: $native) -> $name<O> { $name(self.0 $op r, PhantomData) }
        }
    };
}
#[derive(Clone, Copy, Debug)]
pub struct I32<O>(i32, PhantomData<O>);
#[derive(Clone, Copy, Debug)]
pub struct Usize<O>(usize, PhantomData<O>);
ops!(I32, i32, Add, add, +);
ops!(I32, i32, Sub, sub, -);
ops!(I32, i32, Div, div, /);
ops!(Usize, usize, Add, add, +);
ops!(Usize, usize, Sub, sub, -);
ops!(Usize, usize, Div, div, /);
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub struct Vec2<T>(pub T, pub T);
impl Vec2<usize> {
    pub fn to_i32(self) -> Vec2<i32> { Vec2(self.0 as i32, self.1 as i32) }
}
impl<T: Add<T>> Add<Self> for Vec2<T> {
    type Output = Vec2<T::Output>;
    fn add(self, other: Self) -> Self::Output { Vec2(self.0 + other.0, self.1 + other.1) }
}
impl<T: Sub<T>> Sub<Self> for Vec2<T> {
    type Output = Vec2<T::Output>;
    fn sub(self, other: Self) -> Self::Output { Vec2(self.0 - other.0, self.1 - other.1) }
}
impl<T: Div<T>> Div<Self> for Vec2<T> {
    type Output = Vec2<T::Output>;
    fn div(self, other: Self) -> Self::Output { Vec2(self.0 / other.0, self.1 / other.1) }
}
#[derive(Clone, Copy, Debug)]
pub struct IntegerBounds { pub position: Vec2<i32>, pub size: Vec2<usize> }
impl IntegerBounds {
    pub fn end(self) -> Vec2<i32> { self.position + self.size.to_i32() }
    pub fn max(self) -> Vec2<i32> { self.end() - Vec2(1, 1) }
    pub fn half(self) -> Vec2<usize> { self.size / Vec2(2, 2) }
}
fn main() {
    let b = IntegerBounds { position: Vec2(1, 2), size: Vec2(10, 20) };
    println!("{:?} {:?} {:?}", b.end(), b.max(), b.half());
    let z: I32<BE> = I32(4, PhantomData);
    println!("{:?} {:?}", (3 + z).0, (z - 1).0);
}
