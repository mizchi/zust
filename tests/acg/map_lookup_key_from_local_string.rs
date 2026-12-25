use std::collections::{BTreeMap, BTreeSet};
fn fields(args: &[String]) -> BTreeSet<&String> {
    let mut found = BTreeSet::new();
    if args.is_empty() {
        return found;
    }
    let text = String::from("{abc}");
    let values = BTreeMap::from_iter(args.iter().map(|s| (s.clone(), s)));
    for seg in text.split('{') {
        if let Some((param, _)) = seg.split_once('}') {
            if let Some(entry) = values.get(param) {
                found.insert(entry);
            }
        }
    }
    found
}
fn main() {
    println!("{:?}", fields(&[String::from("abc")]));
}
