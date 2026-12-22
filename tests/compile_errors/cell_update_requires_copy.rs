// `Cell::update` reads the value out and writes the closure's result back, so
// like std it takes only `T: Copy`: a nested update must not free a value the
// outer one still holds.
use std::cell::Cell;
fn main() {
    let c = Cell::new(String::from("a"));
    c.update(|s| s + "b");
}
