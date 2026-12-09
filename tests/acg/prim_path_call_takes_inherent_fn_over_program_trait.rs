// `u128::from_str_radix(..)` / `<u32>::from_str_radix(..)` with a trait impl of the program's for the number that
// has a fn of the name too (num-traits' `impl Num for u32`, whose body is that call): std's inherent fn, as rustc's
// path lookup takes an inherent fn before a trait's. Before, the program's fn was taken and called itself until the
// stack overflowed (#1340). `<T as Num>::` / `T::` in a generic fn and `<u64 as Loose>::` still call the traits' fns.
// So with a trait of other parameters (`Narrow`'s radix: u8, indexed first) too; and `str::is_absolute` beside the
// prelude's Path adapters (`impl __PathExt for str`, Path = str) is the program's trait's, str having no such fn
use std::num::ParseIntError;
use std::path::Path;
pub trait Narrow: Sized { fn from_str_radix(s: &str, radix: u8) -> Option<Self>; }
impl Narrow for u64 { fn from_str_radix(s: &str, radix: u8) -> Option<Self> { u64::from_str_radix(s, radix as u32).ok().map(|v| v + 2) } }
pub trait TextFlag { fn is_absolute(&self) -> bool; }
impl TextFlag for str { fn is_absolute(&self) -> bool { true } }
pub trait Num: Sized {
    type E: std::fmt::Debug;
    fn from_str_radix(str: &str, radix: u32) -> Result<Self, Self::E>;
}
pub trait Loose: Sized { fn from_str_radix(s: &str, radix: u32) -> Option<Self>; }
macro_rules! imp {
    ($($t:ty)*) => ($(
        impl Num for $t { type E = ParseIntError; fn from_str_radix(s: &str, radix: u32) -> Result<Self, ParseIntError> { <$t>::from_str_radix(s, radix) } }
    )*)
}
imp!(u8 u16 u32 u64 u128 usize i8 i16 i32 i64 i128 isize);
impl Loose for u64 { fn from_str_radix(s: &str, radix: u32) -> Option<Self> { u64::from_str_radix(s, radix).ok().map(|v| v + 1) } }
fn generic<T: Num>(s: &str, r: u32) -> Option<T> { T::from_str_radix(s, r).ok() }
fn generic2<T: Num>(s: &str) -> Result<T, T::E> { <T as Num>::from_str_radix(s, 8) }
fn main() {
    println!("{:?} {:?}", u128::from_str_radix("ff", 16), i128::from_str_radix("-ff", 16));
    println!("{:?}", <u16 as Num>::from_str_radix("12", 10));
    println!("{:?}", <u64 as Loose>::from_str_radix("12", 10));
    println!("{:?}", u64::from_str_radix("12", 10));
    println!("{:?} {:?}", generic::<i32>("-42", 10), generic::<u8>("300", 10));
    println!("{:?}", generic2::<usize>("17"));
    let x: Result<u32, _> = Num::from_str_radix("zz", 36);
    println!("{:?}", x);
    println!("{:?}", "42".parse::<u8>());
    println!("{:?}", <u64 as Narrow>::from_str_radix("12", 10));
    let flag: fn(&str) -> bool = str::is_absolute;
    println!("{} {} {:?}", flag("relative"), str::is_absolute("relative"), Path::new("/a/b").parent());
}
