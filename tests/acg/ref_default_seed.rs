use std::marker::PhantomData;
trait Seed {
    type Value;
    fn value(self) -> Self::Value;
}
impl<T: Default> Seed for PhantomData<T> {
    type Value = T;
    fn value(self) -> T {
        T::default()
    }
}
trait Seq {
    type Error;
    fn seed<T: Seed>(&mut self, seed: T) -> Result<Option<T::Value>, Self::Error>;
    fn next<T: Default>(&mut self) -> Result<Option<T>, Self::Error> {
        self.seed(PhantomData)
    }
}
impl<A: Seq + ?Sized> Seq for &mut A {
    type Error = A::Error;
    fn seed<T: Seed>(&mut self, seed: T) -> Result<Option<T::Value>, Self::Error> {
        (**self).seed(seed)
    }
}
struct W<V>(V);
impl<V> Seq for &mut W<V> {
    type Error = u8;
    fn seed<T: Seed>(&mut self, seed: T) -> Result<Option<T::Value>, Self::Error> {
        Ok(Some(seed.value()))
    }
}
fn visit<A: Seq>(mut a: A) -> Result<Option<String>, A::Error> {
    a.next()
}
fn main() {
    let mut w = W(12);
    println!("{:?}", visit(&mut w));
}
