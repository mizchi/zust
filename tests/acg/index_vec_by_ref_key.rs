// A Vec indexed by a reference to a key of the program's, `impl Index<&Key> for Vec<u32>` with `Output = bool`: `v[&key]`
// is the impl's (inferred `bool`), and `self[k.0]` inside it the Vec's own
use std::ops::Index;
struct Key(usize);
impl Index<&Key> for Vec<u32> {
    type Output = bool;
    fn index(&self, k: &Key) -> &bool {
        if self[k.0] > 1 { &true } else { &false }
    }
}
fn main() {
    let v = vec![1u32, 2, 3];
    let key = Key(1);
    let result = v[&key];
    println!("{} {}", result, !v[&Key(0)]);
}
