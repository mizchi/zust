use std::cell::Cell;
use std::ops::{Deref, DerefMut};

struct Values {
    shared: Cell<u32>,
    mutable: u32,
    values: Vec<u32>,
}

impl Deref for Values {
    type Target = Vec<u32>;
    fn deref(&self) -> &Self::Target {
        self.shared.set(self.shared.get() + 1);
        &self.values
    }
}

impl DerefMut for Values {
    fn deref_mut(&mut self) -> &mut Self::Target {
        self.mutable += 1;
        &mut self.values
    }
}

fn main() {
    let mut values = Values { shared: Cell::new(0), mutable: 0, values: Vec::new() };
    (*values).push(7);
    let len = (*values).len();
    println!("{len} {} {}", values.shared.get(), values.mutable);
}
