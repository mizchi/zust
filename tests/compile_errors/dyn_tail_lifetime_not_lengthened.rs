use std::cell::RefCell;

trait Tr {
    fn get(&self) -> u8;
}
impl Tr for u8 {
    fn get(&self) -> u8 {
        *self
    }
}

struct W<T: ?Sized> {
    c: RefCell<T>,
}

// (shortening the object's lifetime is an unsizing coercion; lengthening it is not)
fn longer<'a>(x: &'a W<dyn Tr + 'a>) -> &'a W<dyn Tr + 'static> {
    x
}

fn main() {
    let w = W { c: RefCell::new(3u8) };
    println!("{}", longer(&w).c.borrow().get());
}
