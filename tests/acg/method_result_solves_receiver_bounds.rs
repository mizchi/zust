use std::ops::Deref;
struct Guard<T>(T, T);
impl<T> Guard<T> { fn new(value: T, deref_to: T) -> Self { Self(value, deref_to) } }
impl<T> Deref for Guard<T> {
    type Target = T;
    fn deref(&self) -> &T { &self.1 }
}
impl<T: ?Sized, G: AsRef<T>> AsRef<T> for Guard<G> {
    fn as_ref(&self) -> &T { self.0.as_ref() }
}
fn consume<F: FnOnce(&[u8]) -> Result<u8, ()>>(f: F) -> Result<u8, ()> {
    let data = Guard(vec![7u8, 8], vec![19u8, 20]);
    let bytes: &[u8] = data.as_ref();
    assert_eq!(bytes[0], 7);
    f(Guard::new(vec![7u8], vec![19u8]).as_ref())
}
fn main() {
    assert_eq!(consume(|bytes| Ok(bytes[0])).ok(), Some(7));
}
