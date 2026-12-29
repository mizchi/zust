use std::any::Any;
use std::collections::{BTreeMap, HashMap};

fn main() {
    let mut map: HashMap<u8, Box<dyn Any>> = HashMap::new();
    map.insert(7, Box::new(12u16));
    println!("{:?}", map.keys());
    println!("{:?}", map.into_keys());
    let mut map = HashMap::new();
    map.insert(3, 17);
    println!("{:?} {:?}", map.keys(), map.values());
    println!("{:?}", map.values_mut());
    println!("{:?}", map.into_values());
    let mut ordered = BTreeMap::new();
    ordered.insert(1, 42);
    println!("{:?} {:?}", ordered.keys(), ordered.values());
}
