struct Collection<T, P>(Vec<T>, P);

impl<T, P: Default> FromIterator<T> for Collection<T, P> {
    fn from_iter<I: IntoIterator<Item = T>>(items: I) -> Self {
        let mut values = Vec::new();
        for item in items {
            values.push(item);
        }
        Collection(values, P::default())
    }
}

impl<T, P: Default> FromIterator<(T, P)> for Collection<T, P> {
    fn from_iter<I: IntoIterator<Item = (T, P)>>(items: I) -> Self {
        let mut values = Vec::new();
        for (item, _) in items {
            values.push(item);
        }
        Collection(values, P::default())
    }
}

fn main() {
    let bytes: Collection<_, bool> = [3u8, 5].into_iter().collect();
    assert_eq!(bytes.0.as_slice(), &[3u8, 5]);
    assert!(!bytes.1);

    let words = [11u16, 17].into_iter().collect::<Collection<_, bool>>();
    assert_eq!(words.0.as_slice(), &[11u16, 17]);
    assert!(!words.1);
}
