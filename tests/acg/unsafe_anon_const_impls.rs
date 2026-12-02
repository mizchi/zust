// Impls in `const _: () = unsafe { .. };`, as a macro writes them (zerocopy's unsafe_impl!): impls of the crate
#![allow(unused_unsafe)]
macro_rules! ui {
    ($t:ty: $tr:ident) => {{ unsafe impl $tr for $t {} }};
    ($t:ty: $($tr:ident),*) => { ui!(@all $t: $($tr),*) };
    (@all $t:ty: $($tr:ident),*) => {{ $( ui!($t: $tr); )* }};
}
unsafe trait A { fn a() -> u32 { 1 } }
unsafe trait B { fn b() -> u32 { 2 } }
const _: () = unsafe {
    ui!(u8: A, B);
    ui!(i8: A, B);
};
fn need<T: A + B>() -> u32 { T::a() + T::b() }
fn main() { println!("{} {}", need::<u8>(), need::<i8>()); }
