use std::sync::atomic::{AtomicU64, Ordering};

trait AtomicTracker<T> {
    fn store(&self, value: T);
    fn get_value(&self) -> T;
}
trait AtomicallyUpdate<T> {
    type AtomicTracker: AtomicTracker<T>;
    fn new_atomic_tracker(init: T) -> Self::AtomicTracker;
}
impl AtomicTracker<u64> for AtomicU64 {
    fn store(&self, value: u64) {
        self.store(value, Ordering::Relaxed);
    }
    fn get_value(&self) -> u64 {
        self.load(Ordering::Relaxed)
    }
}
impl AtomicallyUpdate<u64> for u64 {
    type AtomicTracker = AtomicU64;
    fn new_atomic_tracker(init: u64) -> AtomicU64 {
        AtomicU64::new(init)
    }
}

struct Assign<T: AtomicallyUpdate<T>> {
    value: T::AtomicTracker,
}
impl<T: AtomicallyUpdate<T> + Default> Assign<T> {
    fn create() -> Self {
        Assign { value: T::new_atomic_tracker(T::default()) }
    }
    fn update(&self, value: T) {
        self.value.store(value)
    }
    fn get(&self) -> T {
        self.value.get_value()
    }
}

// (the associated type by a supertrait of the parameter's bound)
trait Number: AtomicallyUpdate<Self> + Default + Copy + Sized {}
impl Number for u64 {}
struct Last<T: AtomicallyUpdate<T>> {
    value: T::AtomicTracker,
}
impl<T: Number> Last<T> {
    fn create() -> Self {
        Last { value: T::new_atomic_tracker(T::default()) }
    }
    fn update(&self, value: T) {
        self.value.store(value)
    }
    fn get(&self) -> T {
        self.value.get_value()
    }
}

fn main() {
    let a: Assign<u64> = Assign::create();
    a.update(5);
    println!("{}", a.get());
    let l: Last<u64> = Last::create();
    l.update(7);
    println!("{}", l.get());
}
