trait Value {
    fn as_value(&self) -> Option<u8>;
}
impl Value for u8 {
    fn as_value(&self) -> Option<u8> {
        Some(*self)
    }
}
fn input() -> &'static [u8] {
    &[1, 2]
}
fn values() -> impl Iterator<Item = u8> {
    input().iter().filter_map(Value::as_value)
}
fn main() {
    println!("{:?}", values().next());
}
