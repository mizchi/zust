use std::collections::BTreeMap;
fn main() {
    let mut traits = BTreeMap::new();
    traits.insert(None, 3);
    traits.insert(Some(2u32), 4);
    let result = traits.remove(&None).unwrap();
    println!("{}", result);
}
