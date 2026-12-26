use std::ops::Index;

trait Equivalent<K> {}
impl<K> Equivalent<K> for K {}

struct Map<K, V>(K, V);

impl<K, V, Q: Equivalent<K>> Index<&Q> for Map<K, V> {
    type Output = V;
    fn index(&self, _: &Q) -> &V {
        &self.1
    }
}

fn main() {
    let map = Map(Some(String::from("key")), 42);
    println!("{}", map[&None]);
}
