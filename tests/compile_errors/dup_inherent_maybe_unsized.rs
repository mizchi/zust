struct W<T: ?Sized>(Box<T>);
impl<T: ?Sized> W<T> {
    fn f(&self) {}
}
impl W<str> {
    fn f(&self) {}
}
fn main() {}
