// A struct whose last field is a `ManuallyDrop<T>` unsizes through it, `Box<W<u8>>` to `Box<W<dyn Tr>>` (syn's
// `NoDrop<dyn IterTrait>`): the constructor's and `ManuallyDrop::new`'s T come from the fields, not from the unsized
// type wanted
use std::mem::ManuallyDrop;
trait Tr {
    fn get(&self) -> u8;
}
impl Tr for u8 {
    fn get(&self) -> u8 {
        *self + 1
    }
}
struct W<T: ?Sized>(ManuallyDrop<T>);
impl<T> W<T> {
    fn new(v: T) -> Self {
        W(ManuallyDrop::new(v))
    }
}
fn main() {
    let a: Box<W<dyn Tr>> = Box::new(W(ManuallyDrop::new(5u8)));
    println!("{}", a.0.get());
    let b: Box<W<dyn Tr>> = Box::new(W::new(6u8));
    println!("{}", b.0.get());
}
