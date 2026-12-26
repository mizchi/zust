// `vec![(a.into(), b.into())].into()` into a type with several `From` impls: the one whose source a Vec of pairs can
// be, `From<Vec<(Value, Value)>>`, and the pairs' `.into()`s then into Value (ciborium's value serializer). Also a
// `vec!` by its path, `std::vec![..]` (ciborium's `use alloc::vec;` names it `::alloc::vec!`)
#[derive(Debug)]
enum Value {
    Text(String),
    Int(u8),
    Bytes(Vec<u8>),
    Array(Vec<Value>),
    Map(Vec<(Value, Value)>),
}

impl From<&str> for Value {
    fn from(s: &str) -> Self {
        Value::Text(s.into())
    }
}
impl From<u8> for Value {
    fn from(n: u8) -> Self {
        Value::Int(n)
    }
}
impl From<Vec<u8>> for Value {
    fn from(b: Vec<u8>) -> Self {
        Value::Bytes(b)
    }
}
impl From<Vec<Value>> for Value {
    fn from(a: Vec<Value>) -> Self {
        Value::Array(a)
    }
}
impl From<Vec<(Value, Value)>> for Value {
    fn from(m: Vec<(Value, Value)>) -> Self {
        Value::Map(m)
    }
}

struct Named {
    name: &'static str,
    data: Vec<Value>,
}

fn end(n: Named) -> Result<Value, ()> {
    Ok(vec![(n.name.into(), n.data.into())].into())
}

fn end_by_path(n: Named) -> Result<Value, ()> {
    Ok(std::vec![(n.name.into(), n.data.into())].into())
}

fn main() {
    let pairs: Value = vec![("k".into(), 7u8.into()), (1u8.into(), "v".into())].into();
    println!("{:?}", end(Named { name: "a", data: vec![Value::Int(1)] }));
    println!("{:?}", pairs);
    println!("{:?}", end_by_path(Named { name: "b", data: vec![] }));
}
