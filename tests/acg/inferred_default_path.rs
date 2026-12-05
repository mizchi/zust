#[derive(Default)]
struct Seed(u32);
struct Registry<K, V, S = Seed> {
    entries: Vec<(K, V)>,
    state: S,
}

impl<K, V> Registry<K, V> {
    fn new() -> Self {
        Self::with_capacity_and_state(0, <_>::default())
    }
}
impl<K, V, S> Registry<K, V, S> {
    fn with_capacity_and_state(cap: usize, state: S) -> Self {
        Self {
            entries: Vec::with_capacity(cap),
            state,
        }
    }
}
fn main() {
    let entries: Registry<u32, bool> = Registry::new();
    println!("{} {}", entries.entries.len(), entries.state.0);
}
