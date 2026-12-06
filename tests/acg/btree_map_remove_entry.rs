use std::borrow::Borrow;
use std::cmp::Ordering;
use std::collections::BTreeMap;

struct Name {
    text: String,
    stamp: u32,
}

impl Borrow<str> for Name {
    fn borrow(&self) -> &str {
        self.text.as_str()
    }
}

impl PartialEq for Name {
    fn eq(&self, other: &Self) -> bool {
        self.text == other.text
    }
}

impl Eq for Name {}

impl Ord for Name {
    fn cmp(&self, other: &Self) -> Ordering {
        self.text.cmp(&other.text)
    }
}

impl PartialOrd for Name {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

fn main() {
    let mut strings = BTreeMap::new();
    strings.insert(String::from("b"), 2);
    strings.insert(String::from("a"), 1);
    strings.insert(String::from("c"), 3);
    let (key, value) = strings.remove_entry("b").unwrap();
    println!("{key} {value} {}", strings.len());
    println!("{:?} {:?}", strings.remove_entry("b"), strings.remove("a"));
    println!("{:?}", strings.remove_entry(&String::from("c")));

    let mut names = BTreeMap::new();
    names.insert(
        Name {
            text: String::from("key"),
            stamp: 17,
        },
        10,
    );
    names.insert(
        Name {
            text: String::from("key"),
            stamp: 99,
        },
        20,
    );
    let (key, value) = names.remove_entry("key").unwrap();
    println!("{} {value} {}", key.stamp, names.is_empty());
}
