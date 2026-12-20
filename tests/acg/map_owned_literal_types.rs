use std::collections::*;
fn main() {
    let m: HashMap<String, u8> = HashMap::from([("k".to_string(), 1)]);
    println!("{m:?}");
    let m: BTreeMap<String, u64> = BTreeMap::from([(String::from("a"), 10)]);
    println!("{m:?}");
}
