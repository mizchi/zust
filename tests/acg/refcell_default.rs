use std::cell::RefCell;

struct Counter(u32);

impl Default for Counter {
    fn default() -> Self {
        Counter(4)
    }
}

fn make<T: Default>() -> T {
    T::default()
}

fn main() {
    let value: RefCell<Counter> = make();
    value.borrow_mut().0 += 3;
    let zero = RefCell::<u32>::default();
    println!("{} {}", value.borrow().0, *zero.borrow());
}
