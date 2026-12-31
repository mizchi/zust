// `try_into` between numbers, into a bool and into and from a char: what each fails with (`Infallible` where std's `From`
// never does), by the method, the path, a generic fn and `?`
#![allow(warnings)]
use std::char::{CharTryFromError, TryFromCharError};
use std::convert::{Infallible, TryFrom, TryInto};
use std::error::Error;
use std::fmt::{Debug, Display};
use std::num::TryFromIntError;

fn to<A, B: TryFrom<A>>(a: A) -> Result<B, B::Error> {
    a.try_into()
}
fn by_path<A, B: TryFrom<A>>(a: A) -> Result<B, B::Error> {
    B::try_from(a)
}
fn wide(n: u32) -> Result<u64, Infallible> {
    n.try_into()
}
fn wide_by_path(n: u32) -> Result<u64, Infallible> {
    u64::try_from(n)
}
fn never<T>(r: Result<T, Infallible>) -> T {
    match r {
        Ok(t) => t,
        Err(e) => match e {},
    }
}
fn both(n: u32) -> Result<(u64, u8), TryFromIntError> {
    Ok((n.try_into()?, n.try_into()?))
}
fn boxed(n: u32) -> Result<char, Box<dyn Error>> {
    let c: char = n.try_into()?;
    let _: u8 = c.try_into()?;
    let _: i64 = n.try_into()?;
    Ok(c)
}
fn letter(n: u32) -> Result<char, CharTryFromError> {
    n.try_into()
}
fn byte(c: char) -> Result<u8, String> {
    let r: Result<u8, _> = c.try_into();
    r.map_err(|e| e.to_string())
}
#[derive(Debug)]
enum Failed {
    Number(TryFromIntError),
    Letter(CharTryFromError),
}
impl From<TryFromIntError> for Failed {
    fn from(e: TryFromIntError) -> Failed {
        Failed::Number(e)
    }
}
impl From<CharTryFromError> for Failed {
    fn from(e: CharTryFromError) -> Failed {
        Failed::Letter(e)
    }
}
fn failed(n: u32) -> Result<(u16, char), Failed> {
    let letter = n.try_into()?;
    Ok((n.try_into()?, letter))
}

fn main() {
    println!("{:?} {:?} {:?}", to::<u32, char>(0x41), to::<u32, char>(0xD800), to::<u8, char>(0x42));
    println!("{:?} {:?} {:?}", by_path::<u32, char>(0x41), by_path::<u8, u32>(7), by_path::<i64, i8>(300));
    println!("{:?} {:?} {:?}", to::<char, u8>('a'), to::<char, u8>('\u{3bb}'), to::<char, u32>('\u{3bb}'));
    println!("{:?} {:?} {:?}", to::<i16, bool>(1), to::<i16, bool>(2), to::<i128, bool>(-1));
    println!("{:?} {:?} {:?}", to::<i8, u128>(-1), to::<u128, i128>(u128::max_value()), to::<bool, u8>(true));
    println!("{} {}", never(wide(3)), never(wide_by_path(4)));
    println!("{:?} {:?}", both(5), both(500));
    println!("{:?} {:?} {:?}", boxed(97), boxed(0xD800).map_err(|e| e.to_string()), boxed(0x3bb).map_err(|e| e.to_string()));
    println!("{:?} {:?} {:?} {:?}", letter(98), letter(0x110000), byte('b'), byte('\u{3bb}'));
    println!("{:?} {:?} {:?}", failed(99), failed(0x10000), failed(0xD800));
    let letters: Vec<char> = [65u32, 0xD800, 66].iter().filter_map(|&n| n.try_into().ok()).collect();
    let all: Result<Vec<char>, _> = [65u32, 66].iter().map(|&n| char::try_from(n)).collect();
    let flags: Result<Vec<bool>, TryFromIntError> = [0u8, 1, 1].iter().map(|&n| n.try_into()).collect();
    println!("{:?} {:?} {:?}", letters, all, flags);
    let small = 300u32.try_into().unwrap_or(0u8);
    let letter = 67u32.try_into().unwrap_or('?');
    println!("{} {}", small, letter);
}
