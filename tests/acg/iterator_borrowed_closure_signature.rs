struct Entry(u8);
struct Bag<T>(Vec<T>);
struct Iter<'a, T: 'a>(std::slice::Iter<'a, T>);

impl<'a, T: 'a> Iterator for Iter<'a, T> {
    type Item = &'a T;
    fn next(&mut self) -> Option<&'a T> { self.0.next() }
}
impl<T> IntoIterator for Bag<T> {
    type Item = T;
    type IntoIter = std::vec::IntoIter<T>;
    fn into_iter(self) -> Self::IntoIter { self.0.into_iter() }
}
impl<'a, T: 'a> IntoIterator for &'a Bag<T> {
    type Item = &'a T;
    type IntoIter = Iter<'a, T>;
    fn into_iter(self) -> Self::IntoIter { Iter(self.0.iter()) }
}
struct Source { entries: Bag<Entry>, label: String }
struct Item<'a> { value: &'a u8, label: &'a str }
fn collect<'a>(source: &'a Source) -> Vec<Item<'a>> {
    (&source.entries).into_iter().map(|v| {
        Item { value: &v.0, label: &source.label }
    }).collect::<Vec<_>>()
}
fn main() {
    let source = Source { entries: Bag(vec![Entry(7), Entry(13)]), label: String::from("items") };
    for item in collect(&source) { println!("{} {}", item.label, item.value); }
}
