// #477 review: `Iterator::any` through a `dyn` of a trait whose supertrait is Iterator has no vtable entry; the
// call is an error, not a call of the empty slot
trait IterTrait<'a, T: 'a>: Iterator<Item = &'a T> {}
impl<'a, T: 'a, I: Iterator<Item = &'a T>> IterTrait<'a, T> for I {}
fn main() {
    let v = [1u8, 2];
    let it: &mut dyn IterTrait<'_, u8> = &mut v.iter();
    println!("{}", it.any(0u8));
}
