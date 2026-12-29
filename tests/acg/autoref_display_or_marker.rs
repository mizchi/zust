// The same with a marker trait as the second bound, and a receiver that is a reference to a reference.

use std::fmt::Display;
trait A: Sized {
    fn k(&self) -> u8 {
        1
    }
}
impl<T> A for &T where T: ?Sized + Display {}
trait B: Sized {
    fn k(&self) -> u8 {
        2
    }
}
struct Er;
trait Nt {}
impl Nt for St {}
struct St;
impl From<St> for Er {
    fn from(_: St) -> Er {
        Er
    }
}
impl<E> B for E where E: Nt {}
fn main() {
    let s = String::new();
    println!("{}", (&s).k());
    println!("{}", (&St).k());
    println!("{}", (&1u8).k());
    println!("{}", (&"a").k());
    let n = 5u8;
    println!("{}", (&n).k());
    println!("{}", (&&n).k());
}
