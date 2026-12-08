use core::marker::PhantomData;

struct Factory;

impl Factory {
    fn token<T>(&self, _: impl Copy) -> Option<PhantomData<T>> {
        Some(PhantomData)
    }
}

fn wrapped() -> Option<impl Sized> {
    Factory.token::<u16>(1u8)
}

fn main() {
    assert!(wrapped().is_some());
}
