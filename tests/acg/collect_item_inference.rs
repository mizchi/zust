enum Pair<T, P> { Punctuated(T, P), End(T) }
struct Bag<T, P>(Vec<Pair<T, P>>);
impl<T, P> FromIterator<Pair<T, P>> for Bag<T, P> {
    fn from_iter<I: IntoIterator<Item = Pair<T, P>>>(values: I) -> Self {
        let mut pairs = Vec::new();
        for pair in values { pairs.push(pair); }
        Bag(pairs)
    }
}
impl<T, P> FromIterator<T> for Bag<T, P> {
    fn from_iter<I: IntoIterator<Item = T>>(values: I) -> Self {
        let mut pairs = Vec::new();
        for value in values { pairs.push(Pair::End(value)); }
        Bag(pairs)
    }
}
struct Input { bag: Bag<u8, char> }
fn main() {
    let mut entries = Vec::new();
    entries.push(Input { bag: Some(Pair::End(17u8)).into_iter().collect() });
    let another: Bag<u8, char> = Some(23u8).into_iter().collect();
    if let Pair::End(n) = &another.0[0] { println!("{n}"); }
    if let Pair::End(n) = &entries[0].bag.0[0] { println!("{n}"); }
}
