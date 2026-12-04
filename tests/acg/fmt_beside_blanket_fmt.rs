use std::collections::BTreeMap;
use std::fmt::{self, Debug};
trait Visitor<'de>: Sized {
    type Value;
    fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result;
}
trait Expected {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result;
}
impl<'de, T: Visitor<'de>> Expected for T {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        self.expecting(f)
    }
}
struct Map {
    map: BTreeMap<String, u8>,
    v: Vec<u8>,
    n: u32,
}
impl Debug for Map {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> Result<(), fmt::Error> {
        self.map.fmt(formatter)?;
        self.v.fmt(formatter)?;
        self.n.fmt(formatter)
    }
}
fn main() {
    let mut m = Map { map: BTreeMap::new(), v: vec![1], n: 3 };
    m.map.insert("a".to_string(), 1);
    println!("{:?}", m);
}
