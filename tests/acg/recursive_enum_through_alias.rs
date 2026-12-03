use std::collections::BTreeMap;
type Obj<K, V> = BTreeMap<K, V>;
type List<T> = Vec<T>;
type Pair<A, B> = (A, B);
pub struct Map<K, V> {
    map: MapImpl<K, V>,
}
type MapImpl<K, V> = BTreeMap<K, V>;
pub enum Value {
    Null,
    Bool(bool),
    Text(String),
    Array(List<Value>),
    Direct(Obj<String, Value>),
    Object(Map<String, Value>),
    Tagged(Pair<u8, Box<Value>>),
}
fn depth(v: &Value) -> usize {
    match v {
        Value::Array(a) => 1 + a.iter().map(depth).max().unwrap_or(0),
        Value::Direct(m) => 1 + m.values().map(depth).max().unwrap_or(0),
        Value::Object(m) => 1 + m.map.values().map(depth).max().unwrap_or(0),
        Value::Tagged((_, b)) => 1 + depth(b),
        _ => 0,
    }
}
fn main() {
    let mut m = Map { map: BTreeMap::new() };
    m.map.insert("a".to_string(), Value::Array(vec![Value::Null, Value::Bool(true), Value::Text("x".to_string())]));
    let mut d = BTreeMap::new();
    d.insert("o".to_string(), Value::Object(m));
    let v = Value::Tagged((1, Box::new(Value::Direct(d))));
    println!("{} {}", depth(&v), std::mem::size_of::<Value>() > 0);
}
