trait View<U: ?Sized> {
    fn view(&self) -> &U;
}
impl<T> View<[T]> for Vec<T> {
    fn view(&self) -> &[T] {
        self
    }
}
trait Src {
    fn n(&self) -> usize;
}
struct Cur<V>(V);
impl<V: View<[u8]>> Src for Cur<V> {
    fn n(&self) -> usize {
        self.0.view().len()
    }
}
fn takes<S: Src>(s: S) -> usize {
    s.n()
}
fn main() {
    println!("len = {}", takes(Cur(Vec::new())));
}
