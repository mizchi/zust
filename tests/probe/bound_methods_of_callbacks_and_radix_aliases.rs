// bigdecimal's generic arithmetic: a method of a type parameter's bound called in a callback of std's Option or
// Result (`T::try_from(b).ok().and_then(|b| checked_pow(..).and_then(|p| b.checked_mul(&p)))`, impl_cmp.rs), where
// the instance's integer has an inherent method of the same name; a fn-local alias of a trait's associated type
// (`type BaseDouble = <R as RadixType>::BaseDouble;`, radix.rs) and of a type whose associated const is read
// (`R10p19::RADIX`); a provided method called through the type (`R::put(&mut c)`); a compound assignment whose
// left side the uses decide (`den *= i`); and a block's glob of std's FpCategory beside std's Component, which
// share the variant name `Normal` (parsing.rs)
#![allow(non_camel_case_types)]
use std::convert::TryFrom;
use std::ops::{MulAssign, Neg};
use std::path::{Component, Path};

trait CheckedMul: Sized {
    fn checked_mul(&self, v: &Self) -> Option<Self>;
}
impl CheckedMul for u64 {
    fn checked_mul(&self, v: &u64) -> Option<u64> {
        u64::checked_mul(*self, *v)
    }
}
impl CheckedMul for u128 {
    fn checked_mul(&self, v: &u128) -> Option<u128> {
        u128::checked_mul(*self, *v)
    }
}
trait Prim: CheckedMul + Copy + Ord + TryFrom<u32> + std::fmt::Debug {}
impl Prim for u64 {}
impl Prim for u128 {}

fn checked_pow<T: Prim>(base: T, n: usize) -> Option<T> {
    let mut r = base;
    for _ in 1..n {
        r = r.checked_mul(&base)?;
    }
    Some(r)
}

fn scaled<T: Prim>(b: u32, ten: T, n: usize) -> Option<T> {
    T::try_from(b).ok().and_then(|b| checked_pow(ten, n).and_then(|p| b.checked_mul(&p)))
}

fn of_option<T: Prim>(x: Option<T>, p: T) -> (Option<T>, bool) {
    (x.and_then(|b| b.checked_mul(&p)), x.is_some_and(|b| b.checked_mul(&p).is_some()))
}

fn of_result<T: Prim>(x: Result<T, ()>, p: Option<T>) -> Option<T> {
    x.ok().and_then(|b| p.and_then(|q| b.checked_mul(&q)))
}

trait RadixType {
    type Base: Copy;
    type BaseDouble;
    const RADIX: Self::BaseDouble;
    fn put(n: &mut Self::Base) {
        let _ = n;
    }
}
struct RADIX_u64;
struct RADIX_10p19_u64;
impl RadixType for RADIX_u64 {
    type Base = u64;
    type BaseDouble = u128;
    const RADIX: u128 = 1u128 << 64;
}
impl RadixType for RADIX_10p19_u64 {
    type Base = u64;
    type BaseDouble = u128;
    const RADIX: u128 = 10_000_000_000_000_000_000;
}

fn rotate(hi: u64, lo: &mut u64) -> u64 {
    type BaseDouble = <RADIX_10p19_u64 as RadixType>::BaseDouble;
    type R10p19 = RADIX_10p19_u64;
    let num = BaseDouble::from(*lo) + (BaseDouble::from(hi) << 64);
    let (q, r) = (num / R10p19::RADIX, num % R10p19::RADIX);
    *lo = q as u64;
    r as u64
}

fn put_through_the_type() -> u32 {
    type R2p64 = RADIX_u64;
    let mut c = 0;
    R2p64::put(&mut c);
    c.leading_zeros() + (R2p64::RADIX >> 64) as u32
}

#[derive(Default, Debug)]
struct Big(u64);
impl MulAssign<u64> for Big {
    fn mul_assign(&mut self, r: u64) {
        self.0 *= r;
    }
}
impl From<u8> for Big {
    fn from(v: u8) -> Big {
        Big(v as u64)
    }
}
fn bump(b: &mut Big) {
    b.0 += 1;
}

fn class(n: f32) -> u8 {
    use std::num::FpCategory::*;
    match n.classify() {
        Nan => 1,
        Infinite => 2,
        Subnormal => 3,
        Normal | Zero => 4,
    }
}

fn normal_components(p: &Path) -> usize {
    p.components().filter(|c| matches!(c, Component::Normal(_))).count()
}

fn main() {
    println!("{:?} {:?}", scaled(3, 10u64, 2), scaled(3, 10u128, 40));
    println!("{:?} {:?}", of_option(Some(3u64), 4u64), of_option(Some(u128::MAX), 2u128));
    println!("{:?} {:?}", of_result(Ok(5u64), Some(6)), of_result(Err(()), Some(6u128)));
    let mut lo = 5u64;
    let r = rotate(3, &mut lo);
    println!("{} {} {}", r, lo, put_through_the_type());
    let mut den = 1u8.into();
    for i in 2..5u64 {
        den *= i;
    }
    bump(&mut den);
    println!("{:?} {}", den, 7i64.neg());
    println!("{} {} {} {}", class(1.0), class(0.0), class(f32::INFINITY), normal_components(Path::new("/a/b")));
}
