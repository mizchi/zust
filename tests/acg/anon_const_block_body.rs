// A macro written `{{ .. }}` inside `const _: () = unsafe { .. }`: the items of the inner block (an enum and
// the impls naming it) are the anonymous const's (zerocopy's `unsafe_impl_for_transparent_wrapper!`). Two
// such blocks each define their own `CastToWrapper`
use std::mem::ManuallyDrop;
use std::num::Wrapping;
trait SizeEq<T: ?Sized> { type CastFrom: Cast; }
trait Cast { fn n() -> u32; }
macro_rules! define_cast {
    (unsafe { $vis:vis $name:ident $(<$tyvar:ident $(: ?$optbound:ident)?>)? = $src:ty => $dst:ty }) => {
        $vis enum $name {}
        impl Cast for $name { fn n() -> u32 { core::mem::size_of::<$dst>() as u32 } }
    };
}
macro_rules! wrap {
    ($vis:vis T $(: ?$optbound:ident)? => $wrapper:ident<T>) => {{
        define_cast!(unsafe { $vis CastToWrapper<T $(: ?$optbound)? > = T => $wrapper<u8> });
        impl<T $(: ?$optbound)?> SizeEq<T> for $wrapper<T> {
            type CastFrom = CastToWrapper;
        }
    }};
}
#[allow(clippy::multiple_unsafe_ops_per_block)]
const _: () = unsafe { wrap!(pub T: ?Sized => ManuallyDrop<T>) };
const _: () = unsafe { wrap!(pub T => Wrapping<T>) };
fn get<A, B: SizeEq<A>>() -> u32 { <B::CastFrom as Cast>::n() }
fn main() {
    println!("{} {}", get::<u8, ManuallyDrop<u8>>(), get::<u16, Wrapping<u16>>());
}
