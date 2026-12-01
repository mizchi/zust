trait EmptyStore<K, V> {
    const EMPTY: Self;
}

impl<K, V> EmptyStore<K, V> for Vec<(K, V)> {
    const EMPTY: Vec<(K, V)> = Vec::new();
}

struct Map<K, V, S = Vec<(K, V)>> {
    values: S,
    marker: std::marker::PhantomData<(K, V)>,
}

impl<K, V, S: EmptyStore<K, V>> Map<K, V, S> {
    fn new() -> Self {
        Self { values: S::EMPTY, marker: std::marker::PhantomData }
    }
}

fn main() {
    let direct = Vec::<(u16, u64)>::EMPTY;
    let inferred: Vec<(u8, u32)> = Vec::EMPTY;
    let map = Map::<u16, u64>::new();
    println!("{} {} {}", direct.len(), inferred.len(), map.values.len());
}
