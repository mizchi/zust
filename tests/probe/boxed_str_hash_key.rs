use std::collections::HashMap;

fn main() {
    let mut entries = HashMap::<Box<str>, u32>::new();
    entries.insert(String::from("answer").into_boxed_str(), 42);
    let key = String::from("answer").into_boxed_str();
    assert_eq!(entries.get(&key), Some(&42));
    assert_eq!(entries.get(&String::from("absent").into_boxed_str()), None);
}
