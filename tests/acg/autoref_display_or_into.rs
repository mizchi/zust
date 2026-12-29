// Two traits of one method name, one on &T of a Display T and one on what converts into a type: the method comes from
// the impl whose bounds hold, at the least borrowed receiver (anyhow's `anyhow_kind`).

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
struct St;
impl From<St> for Er {
    fn from(_: St) -> Er {
        Er
    }
}
impl<E> B for E where E: Into<Er> {}
fn main() {
    let s = String::new();
    println!("{}", (&s).k());
    println!("{}", (&St).k());
    println!("{}", (&1u8).k());
    println!("{}", (&"a").k());
}
