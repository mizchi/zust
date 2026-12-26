use std::borrow::Cow;
trait Print {
    fn print(&self);
}
#[derive(Clone)]
struct Item(i32);
impl Print for Item {
    fn print(&self) {
        println!("{}", self.0);
    }
}
impl<T: ?Sized + ToOwned + Print> Print for Cow<'_, T> {
    fn print(&self) {
        (**self).print();
    }
}
impl<T: ?Sized + Print> Print for &T {
    fn print(&self) {
        (**self).print();
    }
}
fn pass<T: Print>(v: T) {
    v.print();
}
fn go(v: &Cow<'_, Item>) {
    pass(v)
}
fn main() {
    go(&Cow::Owned(Item(1)));
}
