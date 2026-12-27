// The default method refers to Read's Target even though S implements
// two other traits with their own Target.
use std::ops::Deref;

trait Other {
    type Target;
}
struct S;
impl Other for S {
    type Target = i8;
}

trait Read {
    type Target: 'static;
    fn producer(&self) -> &'static dyn Fn() -> Self::Target;
}
trait ReadExt: Read {
    fn callable(&self) -> &'static dyn Fn() -> Self::Target {
        self.producer()
    }
}
impl<T: Read> ReadExt for T {}
impl Read for S {
    type Target = u32;
    fn producer(&self) -> &'static dyn Fn() -> u32 {
        &|| 42u32
    }
}
impl Deref for S {
    type Target = dyn Fn() -> u32;
    fn deref(&self) -> &Self::Target {
        ReadExt::callable(self)
    }
}
fn main() {
    let f = S.deref();
    println!("{}", f());
}
