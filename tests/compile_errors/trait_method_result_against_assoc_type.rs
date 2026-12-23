trait Store {
    type Key;
    fn get(&self, k: Self::Key) -> Option<u8>;
    fn first(&self) -> Self::Key;
}
struct S;
impl Store for S {
    type Key = String;
    fn get(&self, k: String) -> Option<u8> { k.bytes().next() }
    fn first(&self) -> &str { "a" }
}
fn main() {}
