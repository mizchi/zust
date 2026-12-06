use core::marker::PhantomData;

trait Store<K> { const EMPTY: Self; }
impl<K> Store<K> for Vec<K> { const EMPTY: Self = Vec::new(); }
impl<K: 'static> Store<K> for &'static [K] { const EMPTY: Self = &[]; }

impl<const N: usize> Store<u32> for [u32; N] { const EMPTY: Self = [0; N]; }

struct Holder<K, S = Vec<K>> {
    storage: S,
    key: PhantomData<K>,
}

impl<K, S: Store<K>> Holder<K, S> {
    const fn new() -> Self {
        Self { storage: S::EMPTY, key: PhantomData }
    }
}

const SLICE: Holder<u32, &'static [u32]> = Holder::new();

const ARRAY: Holder<u32, [u32; 2]> = Holder::new();

fn main() {
    let mut v = Holder::<u32>::new();
    v.storage.push(3);
    let explicit = <&[u32] as Store<u32>>::EMPTY;
    println!("{} {} {} {:?}", v.storage[0], SLICE.storage.len(), explicit.len(), ARRAY.storage);
}
