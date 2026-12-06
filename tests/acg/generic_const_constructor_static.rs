mod backing {
    pub struct Factory<T, F = fn() -> T> {
        extra: u32,
        init: F,
        marker: std::marker::PhantomData<T>,
    }
    impl<T, F> Factory<T, F> {
        pub const fn new(init: F) -> Factory<T, F> {
            Factory { extra: 7, init, marker: std::marker::PhantomData }
        }
    }
    impl<T> Factory<T> {
        pub fn value(&self) -> (u32, T) { (self.extra, (self.init)()) }
    }
}
mod exports { pub use crate::backing::Factory; }
use exports::Factory;
fn make() -> u32 { 29 }
static VALUE: Factory<u32> = Factory::new(make);
fn main() {
    let (a, b) = VALUE.value();
    println!("{} {}", a, b);
}
