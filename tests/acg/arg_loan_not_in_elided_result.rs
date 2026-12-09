// A reference argument of an elided lifetime, or a value of the fn's own type parameter the result does not name,
// beside a result whose elided region is `&mut self`'s: the result holds no loan of what the argument borrows, so
// a local the argument was made of may go away while the result is used (schemars' Value::pointer_mut, with
// `segment = &replaced` in the loop). And a local bound again on a loop's back edge holds no loan of the iteration
// before.
use std::collections::BTreeMap;

pub struct Map { m: BTreeMap<String, Value> }
pub enum Value { Obj(Map), Num(i64) }
pub enum Entry<'a> { Occupied(&'a mut Value), Vacant(&'a mut Map, String) }

impl Map {
    pub fn entry<S: Into<String>>(&mut self, key: S) -> Entry<'_> {
        let k: String = key.into();
        if self.m.contains_key(&k) { Entry::Occupied(self.m.get_mut(&k).unwrap()) } else { Entry::Vacant(self, k) }
    }
    pub fn get(&mut self, key: &str) -> Option<&mut Value> {
        self.m.get_mut(key)
    }
}

impl Value {
    fn as_object_mut(&mut self) -> Option<&mut Map> {
        match self { Value::Obj(m) => Some(m), _ => None }
    }
}

fn pointer_mut<'a>(mut object: &'a mut Map, pointer: &str) -> Option<&'a mut Map> {
    for mut segment in pointer.split('/') {
        let replaced: String;
        if segment.contains('~') {
            replaced = segment.replace("~1", "/");
            segment = &replaced;
        }
        let next = match object.entry(segment) {
            Entry::Occupied(o) => o,
            Entry::Vacant(_, _) => return None,
        };
        object = next.as_object_mut()?;
    }
    Some(object)
}

fn get_owned<'a>(object: &'a mut Map, key: &str) -> Option<&'a mut Value> {
    let k: String = key.to_uppercase();
    let s: &str = &k;
    let found = object.get(s);
    found
}

fn total(segs: &[&str]) -> usize {
    let mut n = 0;
    for i in 0..segs.len() {
        let mut seg = segs[i];
        let replaced: String = seg.replace('~', "/");
        seg = &replaced;
        n += seg.len();
    }
    n
}

fn main() {
    let mut inner = Map { m: BTreeMap::new() };
    inner.m.insert("b".into(), Value::Num(1));
    let mut root = Map { m: BTreeMap::new() };
    root.m.insert("a/x".into(), Value::Obj(inner));
    root.m.insert("K".into(), Value::Num(7));
    println!("{}", pointer_mut(&mut root, "a~1x").map(|m| m.m.len()).unwrap_or(99));
    println!("{}", pointer_mut(&mut root, "nope").is_none());
    match get_owned(&mut root, "k") {
        Some(Value::Num(n)) => println!("{n}"),
        _ => println!("none"),
    }
    println!("{}", total(&["a~b", "cd"]));
}
