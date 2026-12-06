use std::ops::{Deref, DerefMut};

struct Guard<T>(T);
impl<T> Deref for Guard<T> {
    type Target = T;
    fn deref(&self) -> &T { &self.0 }
}
impl<T> DerefMut for Guard<T> {
    fn deref_mut(&mut self) -> &mut T { &mut self.0 }
}
fn update(bytes: &mut [u8]) {
    bytes[0] += 1;
}
fn read(bytes: &[u8]) -> u8 {
    bytes[0]
}
fn main() {
    let mut data = [42u8, 7];
    let mut guard = Guard(&mut data[..]);
    update(&mut guard);
    println!("{} {}", read(&guard), guard[1]);
}
