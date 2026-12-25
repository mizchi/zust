type Key = u128;
fn read(bytes: &[u8]) -> Option<Key> {
    let take = |n| bytes.get(..n);
    let x = Key::from_le_bytes(take(16)?.try_into().ok()?);
    Some(x)
}
fn main() {
    println!("{}", read(&[1; 16]).unwrap());
}
