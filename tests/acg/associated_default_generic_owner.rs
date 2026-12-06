struct Store<T = u32>(Option<T>);

impl<T> Default for Store<T> {
    fn default() -> Self {
        Self(None)
    }
}

impl<T> Store<T> {
    fn push(&mut self, value: T) {
        self.0 = Some(value);
    }
}

fn fill<T>(value: T) -> Store<T> {
    let mut store = Store::default();
    store.push(value);
    store
}

fn set_number(store: &mut Store<u32>) {
    store.push(42);
}

struct Special<T = u32>(T);

impl Special<u32> {
    fn default() -> u32 {
        19
    }
}

fn main() {
    let mut fixed = <Store>::default();
    set_number(&mut fixed);
    println!("{} {} {}", fill("rust").0.unwrap(), fixed.0.unwrap(), <Special>::default());
}
