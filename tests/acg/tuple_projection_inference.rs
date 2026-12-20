trait Collect {
    type Elem;
}
impl<A> Collect for (A, A) {
    type Elem = A;
}
impl<A> Collect for (A, A, A) {
    type Elem = A;
}
trait Homogeneous: Collect {}
impl<T: Collect> Homogeneous for T {}
trait Windows: Iterator {
    fn pair<T>(mut self) -> T::Elem
    where
        Self: Sized + Iterator<Item = T::Elem>,
        T: Homogeneous,
    {
        self.next().unwrap()
    }
}
impl<I: Iterator> Windows for I {}
fn main() {
    println!("{}", (1u8..=4).pair::<(_, _)>());
}
