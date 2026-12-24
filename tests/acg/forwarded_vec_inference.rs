// Infer a byte buffer through a blanket bound and a pair through nested Into calls.
trait Sink { type Error; }
impl<T: std::io::Write> Sink for T { type Error = std::io::Error; }
struct Wrapper<T>(T);
impl<T: Sink> Sink for Wrapper<T> { type Error = T::Error; }
fn write_to<W: Sink>(_: W) where W::Error: std::fmt::Debug {}

enum Value {
    Text(String),
    Map(Vec<(Value, Value)>),
}
impl From<&str> for Value {
    fn from(s: &str) -> Self { Value::Text(s.to_string()) }
}
impl From<Vec<(Value, Value)>> for Value {
    fn from(pairs: Vec<(Value, Value)>) -> Self { Value::Map(pairs) }
}
impl From<Vec<Value>> for Value {
    fn from(_: Vec<Value>) -> Self { panic!() }
}
impl From<Vec<u8>> for Value {
    fn from(_: Vec<u8>) -> Self { panic!() }
}
fn pair(name: &str, value: &str) -> Value {
    vec![(name.into(), value.into())].into()
}
fn main() {
    let mut buf = Vec::new();
    write_to(&mut buf);
    println!("{}", buf.len());
    if let Value::Map(pairs) = pair("key", "value") {
        if let (Value::Text(k), Value::Text(v)) = &pairs[0] {
            println!("{}={}", k, v);
        }
    }
}
