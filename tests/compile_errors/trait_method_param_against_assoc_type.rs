trait Store {
    type Key;
    fn put(&mut self, k: Self::Key);
}
struct S(Vec<String>);
impl Store for S {
    type Key = String;
    fn put(&mut self, k: &str) { self.0.push(k.to_string()) }
}
fn main() {}
