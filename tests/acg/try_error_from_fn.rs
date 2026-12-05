// A `?` on a call whose error type nothing else gives: the fn's own error type, as the one `From` impl rustc
// finds (serde's derives: `None => _serde::__private::de::missing_field("x")?`).
trait Error: Sized {
    fn custom(msg: String) -> Self;
}
#[derive(Debug)]
struct Fail(String);
impl Error for Fail {
    fn custom(msg: String) -> Self {
        Fail(msg)
    }
}
trait Access {
    type Error: Error;
}
struct Map;
impl Access for Map {
    type Error = Fail;
}
fn missing_field<V, E>(field: &'static str) -> Result<V, E>
where
    V: Default,
    E: Error,
{
    if field == "x" {
        Ok(V::default())
    } else {
        Err(E::custom(format!("missing field `{field}`")))
    }
}
fn run<A: Access>(_map: A, a: Option<i32>, b: Option<String>) -> Result<(i32, String), A::Error> {
    let mut __field0: Option<i32> = None;
    let mut __field1: Option<String> = None;
    if a.is_some() {
        __field0 = a;
    }
    if b.is_some() {
        __field1 = b;
    }
    let __field0 = match __field0 {
        Some(__field0) => __field0,
        None => missing_field("x")?,
    };
    let __field1 = match __field1 {
        Some(__field1) => __field1,
        None => missing_field("y")?,
    };
    Ok((__field0, __field1))
}
fn main() {
    println!("{:?}", run(Map, Some(3), Some("s".to_string())));
    println!("{:?}", run(Map, None, Some("s".to_string())));
    println!("{:?}", run(Map, Some(3), None));
}
