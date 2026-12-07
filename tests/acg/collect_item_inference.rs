enum Pair<T, P> { Punctuated(T, P), End(T) }
struct Bag<T, P>(Vec<Pair<T, P>>);
impl<T, P> FromIterator<Pair<T, P>> for Bag<T, P> {
    fn from_iter<I: IntoIterator<Item = Pair<T, P>>>(values: I) -> Self {
        let mut pairs = Vec::new();
        for pair in values { pairs.push(pair); }
        Bag(pairs)
    }
}
impl<P> FromIterator<u8> for Bag<u8, P> {
    fn from_iter<I: IntoIterator<Item = u8>>(values: I) -> Self {
        let mut pairs = Vec::new();
        for value in values { pairs.push(Pair::End(value)); }
        Bag(pairs)
    }
}
struct Wrapper<T>(T);
impl<T, P, X> FromIterator<Wrapper<X>> for Bag<T, P> {
    fn from_iter<I: IntoIterator<Item = Wrapper<X>>>(values: I) -> Self {
        for _ in values {}
        Bag(Vec::new())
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
