#[derive(Clone, Copy)]
struct Key;
impl core::ops::Index<Key> for [u8] {
    type Output = u8;
    fn index(&self, _: Key) -> &u8 { &self[0] }
}
fn main() {
    let mut values = [1u8, 2];
    values[Key] = 9;
}
