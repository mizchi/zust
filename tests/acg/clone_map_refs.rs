use std::collections::HashMap;
#[derive(Clone, Eq, PartialEq, Hash)]
struct Key(String);
fn main() {
    let key = Key(String::from("x"));
    let val = String::from("y");
    let mut map = HashMap::new();
    map.insert(&key, &val);
    let copy = map.clone();
    for (k, v) in copy {
        println!("{} {}", std::ptr::eq(k, &key), std::ptr::eq(v, &val));
    }
}
