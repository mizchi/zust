use std::collections::{HashMap, HashSet};

fn boxed(text: &str) -> Box<str> { String::from(text).into_boxed_str() }

fn main() {
    let mut keys = HashSet::new();
    println!("{} {} {}", keys.insert(boxed("猫")), keys.insert(boxed("é")), keys.insert(boxed("猫")));
    let mut values = HashMap::new();
    values.insert(boxed(""), 2u8);
    values.insert(boxed("猫"), 3);
    println!("{:?} {:?}", values.get(&boxed("猫")), values.get(&boxed("")));
}
