use std::fmt::{self, Debug, Display, Formatter};
use std::ops::Deref;
struct Wrap<'a, T: ?Sized>(&'a T);
impl<T: ?Sized> Deref for Wrap<'_, T> {
    type Target = T;
    fn deref(&self) -> &T {
        self.0
    }
}
impl<T: ?Sized + Display> Display for Wrap<'_, T> {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        self.deref().fmt(f)
    }
}
impl<T: ?Sized + Debug> Debug for Wrap<'_, T> {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        self.deref().fmt(f)
    }
}

fn main() {
    let a = String::from("abc");
    let w = Wrap(&a);
    println!("{} {:?}", w, w);
    let n = Wrap(&7u32);
    println!("{} {:?}", n, n);
}
