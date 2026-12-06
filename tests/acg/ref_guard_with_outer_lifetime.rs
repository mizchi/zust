use std::cell::{Ref, RefCell};

struct State(RefCell<u32>);
struct Entered<'a>(&'a State);

impl<'a> Entered<'a> {
    fn current(&self) -> Ref<'a, u32> {
        self.0.0.borrow()
    }
}

impl Drop for Entered<'_> {
    fn drop(&mut self) {
        println!("exit");
    }
}

fn read<T>(state: &State, f: impl FnOnce(&u32) -> T) -> Option<T> {
    let entered = Entered(state);
    Some(f(&entered.current()))
}

fn main() {
    println!("{:?}", read(&State(RefCell::new(29)), |value| *value));
}
