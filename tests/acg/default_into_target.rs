enum Value { Int(u32), Ref }
enum Maybe<T = Value> { Known(T), Bottom }
struct Handle;

impl From<Value> for Maybe {
    fn from(value: Value) -> Self { Maybe::Known(value) }
}

impl Into<Maybe> for Handle {
    fn into(self) -> Maybe { Maybe::Known(Value::Ref) }
}

fn encode<T: Into<Maybe>>(value: T) -> u32 {
    match value.into() {
        Maybe::Known(Value::Int(n)) => n,
        Maybe::Known(Value::Ref) => 1,
        Maybe::Bottom => 0,
    }
}

fn main() {
    println!("{} {} {}", encode(Value::Int(42)), encode(Handle), encode(Maybe::<Value>::Bottom));
}
