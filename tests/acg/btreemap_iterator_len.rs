use std::collections::BTreeMap;

fn main() {
    let mut map = BTreeMap::new();
    map.insert(1, 2);
    map.insert(3, 4);

    let mut values = map.into_values().map(|value| value + 10);
    println!("{} {:?}", values.len(), values.next());
    println!("{} {:?}", values.len(), values.next());
    println!("{}", values.len());
}
