use std::borrow::Borrow;
use std::marker::PhantomData;

struct Map<K, V, S = Vec<(K, V)>> {
    values: S,
    marker: PhantomData<(K, V)>,
}

impl<K, V, S: Default> Map<K, V, S> {
    fn new() -> Self {
        Self { values: S::default(), marker: PhantomData }
    }

    fn tagged<T>(tag: T) -> (Self, T) {
        (Self::new(), tag)
    }
}

impl<K, V, S> Map<K, V, S> {
    fn key_width<Q: ?Sized>(&self, key: &Q) -> usize
    where
        K: Borrow<Q>,
    {
        let _ = &self.values;
        std::mem::size_of_val(key)
    }
}

fn main() {
    let map = Map::<u16, u64>::new();
    let (tagged, tag) = Map::<i64, u8, Vec<(i64, u8)>>::tagged::<u8>(7);
    println!("{} {} {}", map.key_width(&12), tagged.key_width(&-12), tag);
}
