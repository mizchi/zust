use std::ops::{Deref, DerefMut};

trait Counter {
    fn increment(&mut self);
    fn read(&self) -> i32;
}

struct Value(i32);
impl Counter for Value {
    fn increment(&mut self) { self.0 += 1; }
    fn read(&self) -> i32 { self.0 }
}

struct Wrapper(Value);
impl Deref for Wrapper {
    type Target = dyn Counter;
    fn deref(&self) -> &Self::Target { &self.0 }
}
impl DerefMut for Wrapper {
    fn deref_mut(&mut self) -> &mut Self::Target { &mut self.0 }
}

fn read(value: &Wrapper) -> i32 {
    let object: &dyn Counter = &**value;
    object.read()
}
fn increment(value: &mut Wrapper) {
    let object: &mut dyn Counter = &mut **value;
    object.increment();
}
fn main() {
    let mut value = Wrapper(Value(7));
    assert_eq!(read(&value), 7);
    increment(&mut value);
    println!("{}", read(&value));
}
