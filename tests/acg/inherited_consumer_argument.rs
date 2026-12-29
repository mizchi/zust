trait Consumer<T> {
    fn width(&self) -> usize;
}
trait Child<I>: Consumer<I> {}
struct Sink;
impl<T> Consumer<T> for Sink {
    fn width(&self) -> usize {
        std::mem::size_of::<T>()
    }
}
impl<T> Child<T> for Sink {}
trait Parallel {
    type Item;
}
impl Parallel for u8 {
    type Item = u16;
}
fn width<U: Parallel, C: Child<U::Item>>(base: C) -> usize {
    base.width()
}
trait Pair<I>: Consumer<(I, I)> {}
impl<T> Pair<T> for Sink {}
fn pair<C: Pair<u32>>(base: C) -> usize {
    base.width()
}
fn main() {
    println!("{} {}", width::<u8, _>(Sink), pair(Sink));
}
