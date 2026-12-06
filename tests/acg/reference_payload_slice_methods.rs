use std::ops::{Deref, DerefMut};

struct Guard<T>(T);

impl<T> Deref for Guard<T> {
    type Target = T;
    fn deref(&self) -> &T {
        &self.0
    }
}

impl<T> DerefMut for Guard<T> {
    fn deref_mut(&mut self) -> &mut T {
        &mut self.0
    }
}

fn main() {
    let mut data = [5u8, 7];
    let mut guard = Guard(&mut data[..]);
    let len = (&guard).len();
    guard.reverse();
    println!("{} {} {}", len, guard[0], guard[1]);
}
