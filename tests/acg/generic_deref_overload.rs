use std::ops::Deref;

struct Outer<T>(Inner<T>);
struct Inner<T>(T);
struct Direct(u8);
struct Delimited(u8);

impl Outer<Direct> {
    fn get(self) -> u8 { self.0.0.0 }
}

impl Inner<Delimited> {
    fn get(&self) -> u8 { self.0.0 }
}

impl<T> Deref for Outer<T> {
    type Target = Inner<T>;

    fn deref(&self) -> &Self::Target { &self.0 }
}

fn wrap<T>(value: T) -> Outer<T> { Outer(Inner(value)) }

fn main() {
    println!("{} {}", wrap(Direct(7)).get(), wrap(Delimited(9)).get());
}
