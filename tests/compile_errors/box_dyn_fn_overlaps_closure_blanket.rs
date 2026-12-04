trait Tr<I> {
    fn go(&mut self, i: I);
}
impl<I, F: FnMut(I)> Tr<I> for F {
    fn go(&mut self, i: I) {
        self(i)
    }
}
impl<I> Tr<I> for Box<dyn FnMut(I) + '_> {
    fn go(&mut self, i: I) {
        (**self)(i)
    }
}
fn main() {}
