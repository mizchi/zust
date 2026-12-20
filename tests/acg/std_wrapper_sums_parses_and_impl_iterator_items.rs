// std's impls that a program's everyday code uses: `Sum` and `Product` into a `Wrapping` or a `Saturating` (of the
// values and of references to them), `FromStr` of `char` (with its ParseCharError), `String`, `PathBuf` and `OsString`,
// a `Box<[T]>`'s `clone` and `to_owned` (the Box, not the slice's to_vec), the Item an `-> impl Iterator<Item = u32>`
// binds as the type of the body's literals (also of an `Option<impl Iterator>`), and a constant array's autoref'd
// borrow returned from a fn (`[1, 2, 3].iter()`), which rustc promotes to a static: here it was a temporary of the
// fn's frame, which the caller read after the frame was gone
use std::num::{Saturating, Wrapping};
use std::path::PathBuf;

fn evens() -> impl Iterator<Item = u32> {
    (0..).step_by(2)
}

fn tens() -> Option<impl Iterator<Item = u64>> {
    Some((1..4).map(|x| x * 10))
}

fn billions() -> impl Iterator<Item = i64> {
    [1, 2, 3].iter().map(|&x| x * 1_000_000_000)
}

fn big() -> impl Iterator<Item = i64> {
    [3_000_000_000, 1].iter().copied()
}

fn statics() -> impl Iterator<Item = &'static i32> {
    [7, 8, 9].iter()
}

fn first_of() -> Option<&'static u8> {
    [5u8, 6].first()
}

fn pairs() -> std::slice::Windows<'static, u16> {
    [1u16, 2, 3].windows(2)
}

// (an iterator with a `sum` of its own, which the method probe takes before Iterator's)
struct Countdown(Vec<Wrapping<u8>>);

impl Iterator for Countdown {
    type Item = Wrapping<u8>;
    fn next(&mut self) -> Option<Wrapping<u8>> {
        self.0.pop()
    }
}

impl Countdown {
    fn sum(self) -> Wrapping<u8> {
        Wrapping(self.0.len() as u8 * 100)
    }
}

fn main() {
    let w: Wrapping<u8> = [Wrapping(200u8), Wrapping(100)].iter().sum();
    let p: Wrapping<u8> = [Wrapping(20u8), Wrapping(30)].into_iter().product();
    let s: Saturating<u8> = [Saturating(200u8), Saturating(100)].iter().sum();
    let q: Saturating<u16> = vec![Saturating(300u16), Saturating(300)].into_iter().product();
    let e: Wrapping<i32> = Vec::<Wrapping<i32>>::new().iter().product();
    let own: Wrapping<u8> = Countdown(vec![Wrapping(1), Wrapping(2)]).sum();
    println!("{} {} {} {} {} {}", w, p, s, q, e, own);

    let cs: Vec<Result<char, String>> = ["", "a", "ab", "é", "日本", "🦀"].iter().map(|s| s.parse::<char>().map_err(|e| e.to_string())).collect();
    println!("{:?} {:?}", cs, "yz".parse::<char>().unwrap_err());
    let st: String = "text".parse().unwrap();
    let pb: PathBuf = "/a/b".parse().unwrap();
    let os: std::ffi::OsString = "os".parse().unwrap();
    println!("{} {:?} {:?}", st, pb, os);

    let b: Box<[i32]> = vec![1, 2].into_boxed_slice();
    let v: Vec<i32> = b.clone().into();
    let o: Box<[i32]> = b.to_owned();
    let n = b.clone().into_vec().len() + b.clone().len();
    println!("{:?} {:?} {}", v, o, n);

    let ev: Vec<u32> = evens().take(4).collect();
    let te: Vec<u64> = tens().unwrap().collect();
    let total: i64 = billions().sum();
    println!("{:?} {:?} {} {:?}", ev, te, total, big().collect::<Vec<_>>());
    println!("{:?} {:?} {:?}", statics().collect::<Vec<_>>(), first_of(), pairs().map(|w| w[0] + w[1]).collect::<Vec<_>>());
}
