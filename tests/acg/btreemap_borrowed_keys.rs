use std::borrow::{Borrow, Cow};
use std::collections::BTreeMap;

fn lookup<'a, Q: ?Sized + Ord>(m: &'a BTreeMap<String, i32>, k: &Q) -> Option<&'a i32>
where
    String: Borrow<Q>,
{
    m.get(k)
}

fn update<'a, Q: ?Sized + Ord>(m: &'a mut BTreeMap<String, i32>, k: &Q) -> Option<&'a mut i32>
where
    String: Borrow<Q>,
{
    m.get_mut(k)
}

fn remove<Q: ?Sized + Ord>(m: &mut BTreeMap<String, i32>, k: &Q) -> Option<(String, i32)>
where
    String: Borrow<Q>,
{
    m.remove_entry(k)
}

#[derive(Ord, PartialOrd, PartialEq, Eq)]
struct Owned(String);
impl Borrow<str> for Owned {
    fn borrow(&self) -> &str { self.0.as_str() }
}

fn main() {
    let mut values = BTreeMap::new();
    values.insert(String::from("three"), 3);
    values.insert(String::from("one"), 1);
    values.insert(String::from("two"), 2);
    assert_eq!(lookup(&values, "two"), Some(&2));
    assert_eq!(lookup(&values, &String::from("one")), Some(&1));
    assert_eq!(lookup(&values, "absent"), None);
    assert!(values.contains_key("one"));
    *update(&mut values, "two").unwrap() = 20;
    assert_eq!(values["two"], 20);
    assert_eq!(values.remove("one"), Some(1));
    assert_eq!(remove(&mut values, "three"), Some((String::from("three"), 3)));

    let mut owned = BTreeMap::new();
    owned.insert(Owned(String::from("key")), 9);
    assert_eq!(owned.get("key"), Some(&9));

    let mut cows: BTreeMap<Cow<'_, str>, i32> = BTreeMap::new();
    cows.insert(Cow::Owned(String::from("cow")), 4);
    assert_eq!(cows.get(&Cow::Borrowed("cow")), Some(&4));
    assert_eq!(cows.get("cow"), Some(&4));
}

impl Owned {
    fn borrow(&self) -> usize { self.0.len() }
}
