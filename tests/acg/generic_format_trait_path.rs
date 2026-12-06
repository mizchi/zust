use std::fmt::{self, Debug, Formatter};
use std::ops::Deref;
struct Inner<T>(T);
impl<T: Debug> Debug for Inner<T> {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result { write!(f, "Inner({:?})", self.0) }
}
struct Outer<T>(Inner<T>);
impl<T> Deref for Outer<T> {
    type Target = Inner<T>;
    fn deref(&self) -> &Self::Target { &self.0 }
}
impl<T: Debug> Debug for Outer<T> {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result { Inner::fmt(self, f) }
}
fn main() { println!("{:?}", Outer(Inner(31u32))); }
