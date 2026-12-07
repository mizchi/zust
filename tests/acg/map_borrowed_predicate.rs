#[derive(Debug)]
struct Entry<'a>(&'a str);
impl<'a> Entry<'a> {
    fn pick<F: FnMut(&Entry<'_>) -> bool>(&mut self, mut f: F) -> Self {
        Entry(if f(self) { self.0 } else { "" })
    }
}
struct Group<'a> { items: Vec<Entry<'a>> }
impl Group<'_> {
    fn pick<F: FnMut(&Entry<'_>) -> bool>(&mut self, mut f: F) -> Self {
        Self { items: self.items.iter_mut().map(|entry| entry.pick(&mut f)).collect() }
    }
}
fn main() {
    let mut group = Group { items: vec![Entry("apple"), Entry("grape")] };
    let filtered = group.pick(|entry| entry.0.starts_with('g'));
    println!("{:?}", filtered.items);
}
