struct Store<T = u32>(Option<T>);

impl<T> Default for Store<T> {
    fn default() -> Self { Self(None) }
}

impl<T> Store<T> {
    fn push(&mut self, value: T) { self.0 = Some(value); }
}

fn main() {
    let mut store = <Store>::default();
    store.push("text");
}
