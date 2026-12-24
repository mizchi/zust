pub trait Pow<RHS> {
    type Output;
    fn pow(self, rhs: RHS) -> Self::Output;
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct C<T> { pub re: T, pub im: T }
macro_rules! pow_impl {
    ($U:ty, $S:ty) => {
        impl<'a, T: Clone + Copy> Pow<$U> for &'a C<T> {
            type Output = (C<T>, &'static str);
            fn pow(self, exp: $U) -> Self::Output { let _ = exp; (*self, stringify!($U)) }
        }
        impl<'a, 'b, T: Clone + Copy> Pow<&'b $U> for &'a C<T> {
            type Output = (C<T>, &'static str);
            fn pow(self, exp: &$U) -> Self::Output { self.pow(*exp) }
        }
        impl<'a, T: Clone + Copy + std::ops::Neg<Output = T>> Pow<$S> for &'a C<T> {
            type Output = (C<T>, &'static str);
            fn pow(self, exp: $S) -> Self::Output { let r = Pow::pow(self, exp as $U); (r.0, stringify!($S)) }
        }
    };
}
pub trait Float: Copy { fn one() -> Self; }
impl Float for f64 { fn one() -> Self { 1.0 } }
impl Float for f32 { fn one() -> Self { 1.0 } }
macro_rules! powf_impl {
    ($F:ty) => {
        impl<'a, T: Float> Pow<$F> for &'a C<T>
        where
            $F: Into<T>,
        {
            type Output = (C<T>, &'static str);
            fn pow(self, exp: $F) -> Self::Output { let _: T = exp.into(); (*self, stringify!($F)) }
        }
        impl<T: Float> Pow<$F> for C<T>
        where
            $F: Into<T>,
        {
            type Output = (C<T>, &'static str);
            fn pow(self, exp: $F) -> Self::Output { let _: T = exp.into(); (self, stringify!($F)) }
        }
    };
}
powf_impl!(f32);
powf_impl!(f64);
pow_impl!(u8, i8);
pow_impl!(u32, i32);
pow_impl!(u64, i64);
fn main() {
    let c = C { re: 1.5f64, im: -0.5 };
    println!("{:?}", (&c).pow(2u32));
    println!("{:?}", (&c).pow(2u64));
    println!("{:?}", (&c).pow(-2i32));
    println!("{:?}", (&c).pow(&7u8));
    println!("{:?}", Pow::pow(&c, 3u32));
    println!("{:?} {:?}", (&c).pow(0.5f32), c.pow(2.0f64));
}
