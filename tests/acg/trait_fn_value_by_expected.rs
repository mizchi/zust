// A trait's fn by the trait's path as a value, where the expected fn's types say what Self is
// (serde's `.map_err(ser::Error::custom)`).
use std::fmt::Write;
mod ser {
    use std::fmt::Display;
    pub trait Error: Sized {
        fn custom<T: Display>(msg: T) -> Self;
    }
    pub trait Make {
        fn make(n: u32) -> Self;
        fn pair(a: Self, b: u8) -> (Self, u8)
        where
            Self: Sized,
        {
            (a, b)
        }
    }
    impl Make for u64 {
        fn make(n: u32) -> u64 {
            n as u64 * 2
        }
    }
    impl Make for String {
        fn make(n: u32) -> String {
            format!("<{n}>")
        }
    }
}
#[derive(Debug)]
struct Fail(String);
impl ser::Error for Fail {
    fn custom<T: std::fmt::Display>(msg: T) -> Self {
        Fail(msg.to_string())
    }
}
#[derive(Debug)]
struct Other(usize);
impl ser::Error for Other {
    fn custom<T: std::fmt::Display>(msg: T) -> Self {
        Other(msg.to_string().len())
    }
}
fn put(s: &mut String, v: i64) -> Result<(), Fail> {
    write!(s, "{v}").map_err(ser::Error::custom)
}
fn fail() -> Result<(), Fail> {
    Err::<(), _>("text").map_err(ser::Error::custom)
}
fn other() -> Result<u8, Other> {
    use ser::Error;
    Err::<u8, _>(String::from("four")).map_err(Error::custom)
}
fn apply<A, R>(a: A, f: impl Fn(A) -> R) -> R {
    f(a)
}
fn twice(n: u32) -> Result<u64, Fail> {
    Ok::<u32, Fail>(n).map(ser::Make::make)
}
fn main() {
    let mut s = String::new();
    println!("{:?} {:?} {:?}", put(&mut s, 5), fail(), other());
    println!("{s}");
    let n: u64 = apply(21u32, <u64 as ser::Make>::make);
    println!("{:?}", twice(4));
    let f: fn(u32) -> String = ser::Make::make;
    println!("{n} {}", f(3));
    let g: fn(u64, u8) -> (u64, u8) = ser::Make::pair;
    println!("{:?}", g(1, 2));
}
