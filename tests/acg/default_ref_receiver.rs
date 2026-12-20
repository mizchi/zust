trait Seq {
    type Error;
    fn seed<T: Default>(&mut self) -> Result<T, Self::Error>;
    fn next<T: Default>(&mut self) -> Result<T, Self::Error> {
        self.seed()
    }
}
impl<A: Seq + ?Sized> Seq for &mut A {
    type Error = A::Error;
    fn seed<T: Default>(&mut self) -> Result<T, Self::Error> {
        (**self).seed()
    }
}
struct W<V>(V);
impl<V> Seq for &mut W<V> {
    type Error = u8;
    fn seed<T: Default>(&mut self) -> Result<T, Self::Error> {
        Ok(T::default())
    }
}
fn visit<A: Seq>(mut a: A) -> Result<i32, A::Error> {
    a.next()
}
fn main() {
    let mut w = W(12);
    println!("{:?}", visit(&mut w));
}
