#[derive(PartialEq, Eq, PartialOrd, Ord, Hash)]
struct Key<'a>(&'a str);

struct Map<K, V>(Option<(K, V)>);

impl<K, V> Map<K, V> {
    fn take<Q>(&mut self, _: &Q) -> Option<(K, V)>
    where
        K: std::borrow::Borrow<Q>,
        Q: Ord + Eq + std::hash::Hash + ?Sized,
    {
        self.0.take()
    }
}

fn main() {
    let stored = String::from("stored");
    let mut map = Map(Some((Key(stored.as_str()), 7)));

    let lookup = String::from("lookup");
    let header = (Key(lookup.as_str()), String::from("header"));
    let key = &header.0;
    let entry = map.take(key).unwrap();
    drop(header);
    let (Key(name), value) = entry;
    assert_eq!(name, "stored");
    assert_eq!(value, 7);
}
