use std::marker::PhantomData;
#[derive(Debug, Default)]
enum T {
    #[default]
    Basic,
    Gold,
}
trait Seed {
    type Value;
    fn deserialize(self) -> Self::Value;
}
impl<V: Default> Seed for PhantomData<V> {
    type Value = V;
    fn deserialize(self) -> V {
        V::default()
    }
}
trait Deserialize {
    fn deserialize() -> Self;
}
impl Deserialize for T {
    fn deserialize() -> Self {
        Self::Gold
    }
}
fn next_value<T: Seed>(seed: T) -> T::Value {
    seed.deserialize()
}
fn main() {
    println!("{:?} {:?}", next_value(PhantomData::<T>), T::deserialize());
}
