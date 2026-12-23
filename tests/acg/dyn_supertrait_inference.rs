use std::ops::Deref;

trait ReadValue<T> {
    fn read(&self) -> T;
}

struct Number(u32);
trait NumberView: ReadValue<u32> + Deref<Target = u32> {}
impl NumberView for Number {}
impl ReadValue<u32> for Number {
    fn read(&self) -> u32 { self.0 + 1 }
}
impl Deref for Number {
    type Target = u32;
    fn deref(&self) -> &u32 { &self.0 }
}

fn read<T>(value: &dyn ReadValue<T>) -> T { value.read() }

fn main() {
    let n = Number(41);
    let view: &dyn NumberView = &n;
    let result = read(view);
    let owned: Box<dyn NumberView> = Box::new(Number(23));
    println!("{} {} {}", result, **view, **owned);
}
