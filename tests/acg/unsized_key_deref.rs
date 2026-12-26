trait KeyRef<Q: ?Sized> {
    fn key(&self) -> &Q;
}

impl KeyRef<str> for &str {
    fn key(&self) -> &str { self }
}

impl KeyRef<[u8]> for &[u8] {
    fn key(&self) -> &[u8] { self }
}

struct Map<K>(K);

impl<K> Map<K> {
    fn contains<Q: Eq + ?Sized>(&self, query: &Q) -> bool
    where
        K: KeyRef<Q>,
    {
        self.0.key() == query
    }
}

fn main() {
    let key = "red".to_string();
    println!("{}", Map("red").contains(&key));
    println!("{}", Map("blue").contains(&key));
    let bytes = vec![10u8, 20];
    let slice: &[u8] = &[10, 20];
    println!("{}", Map(slice).contains(&bytes));
}
