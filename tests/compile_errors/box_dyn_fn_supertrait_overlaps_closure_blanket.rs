trait Sub: FnMut(u8) {}
trait Tr {
    fn go(&mut self);
}
impl<F: FnMut(u8)> Tr for F {
    fn go(&mut self) {
        self(1)
    }
}
impl<T> Tr for Box<dyn Sub<Output = T> + '_> {
    fn go(&mut self) {}
}
fn main() {}
