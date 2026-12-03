trait Tag<T: ?Sized> {}
impl<T: ?Sized> Tag<T> for &T {}
impl<U> Tag<str> for U {}
fn main() {}
