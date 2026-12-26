struct Entries<V, K>(Vec<(K, V)>);
impl<K, V> FromIterator<(K, V)> for Entries<V, K> {
    fn from_iter<I: IntoIterator<Item = (K, V)>>(iter: I) -> Self {
        Self(iter.into_iter().collect())
    }
}
fn main() {
    let pairs = [(3u8, vec![5u32])].into_iter().collect::<Entries<_, _>>();
    let empty = &Vec::new();
    let first = pairs.0.first().map(|(_, value)| value).unwrap_or(empty);
    println!("{:?}", first);
}
