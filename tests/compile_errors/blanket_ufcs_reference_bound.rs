trait Tag {}
impl Tag for u8 {}
trait Count {
    fn bytes(&self) -> usize;
}
impl<T: Tag> Count for T {
    fn bytes(&self) -> usize {
        std::mem::size_of::<Self>()
    }
}
fn main() {
    Count::bytes(&&5u8);
}
