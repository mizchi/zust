use std::borrow::Borrow;
#[derive(PartialEq, Eq)]
struct Key((u8, u8));
impl Borrow<(u8, u8)> for Key {
    fn borrow(&self) -> &(u8, u8) {
        &self.0
    }
}
fn equivalent<Q: Eq, K: Borrow<Q>>(q: &Q, k: &K) -> bool {
    PartialEq::eq(q, k.borrow())
}
fn main() {
    let key = Key((1, 2));
    println!(
        "{} {}",
        equivalent(&key, &key),
        equivalent(&(1u8, 2u8), &key)
    );
    println!("{} {}", key.0.eq(&(1u8, 2u8)), key.0.ne(&(2u8, 3u8)));
}
