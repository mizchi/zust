use std::collections::HashMap;

fn main() {
    let mut map = HashMap::new();
    assert_eq!(map.insert((), 1), None);
    assert_eq!(map.insert((), 2), Some(1));
    assert_eq!(map.get(&()), Some(&2));
    assert_eq!(map.remove(&()), Some(2));
    assert!(map.is_empty());
}
