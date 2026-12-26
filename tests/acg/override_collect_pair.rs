struct Entries<'a>(std::slice::Iter<'a, (String, u32)>);
fn refs(entry: &(String, u32)) -> (&String, &u32) {
    (&entry.0, &entry.1)
}
impl<'a> Iterator for Entries<'a> {
    type Item = (&'a String, &'a u32);
    fn next(&mut self) -> Option<Self::Item> {
        self.0.next().map(refs)
    }
    fn collect<C: FromIterator<Self::Item>>(self) -> C {
        self.0.map(refs).collect()
    }
}
fn emit(key: &str, value: &u32) {
    println!("{} {}", key, value);
}
fn main() {
    let data = [(String::from("key"), 7)];
    let entries = Entries(data.iter()).collect::<Vec<_>>();
    for (key, value) in entries {
        emit(key, value);
    }
}
