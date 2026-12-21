use std::any::Any;
trait P {
    fn put<F: Any>(&mut self, f: F) -> bool;
}
struct S;
impl P for S {
    fn put<F: Any + 'static>(&mut self, _f: F) -> bool {
        true
    }
}
trait Plugin: 'static {}
trait Special: Plugin {}
trait Listener {
    fn run<T: Special>(item: T);
}
impl Listener for S {
    fn run<T: Special + 'static>(_: T) {}
}
fn main() {
    println!("{}", S.put(1u8));
}
