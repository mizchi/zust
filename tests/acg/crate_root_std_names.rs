// A crate root's own names beside std's (#254):
// - a `macro_rules!` body in `( .. );` keeps its `#[cfg($c)]` item for the expansion (litemap's `litemap_impl!`);
// - `fmt::Error` / `t::Duration` through a `use` of std's module, beside the program's own `Error` / `Duration`
//   (vcpkg's `error::Error`);
// - `impl From<Domain> for c_int`, a C type of core::ffi (socket2);
// - `vec::Drain<'a, T>` as a field of the program's own `Drain` (slab), and `v.drain(..).next()`
use std::ffi::c_int;
use std::fmt;
use std::time as t;
use std::vec;

macro_rules! def(
    ($c:meta, $name:ident) => {
        #[cfg($c)]
        pub struct $name(pub u8);
    };
);
def!(all(), Kept);
def!(any(), Dropped);

#[derive(Debug)]
pub struct Error;
impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter) -> Result<(), fmt::Error> {
        write!(f, "own error")
    }
}
pub struct Duration(u8);

pub struct Domain(c_int);
impl From<Domain> for c_int {
    fn from(d: Domain) -> c_int {
        d.0 * 2
    }
}

pub struct Drain<'a, T> {
    inner: vec::Drain<'a, T>,
    left: usize,
}
impl<'a, T> Iterator for Drain<'a, T> {
    type Item = T;
    fn next(&mut self) -> Option<T> {
        let x = self.inner.next();
        if x.is_some() {
            self.left -= 1;
        }
        x
    }
}

fn main() {
    println!("{}", Kept(3).0);
    println!("{} {:?}", Error, Error);
    let d = t::Duration::from_millis(1500);
    println!("{:?} {}", d, Duration(4).0);
    let n: c_int = Domain(21).into();
    println!("{}", n);
    let mut v = vec![1, 2, 3, 4, 5];
    let mut dr = Drain { inner: v.drain(1..4), left: 3 };
    let a = dr.next();
    println!("{:?} {}", a, dr.left);
    let s: i32 = dr.sum();
    println!("{} {:?}", s, v);
    let mut w = vec![7u8, 8];
    let first = w.drain(..).next();
    println!("{:?} {}", first, w.len());
}
