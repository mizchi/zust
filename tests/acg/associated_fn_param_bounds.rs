// The two parameters can have the same concrete type. Their individual
// bounds select the source type before arguments are coerced.
enum Value {
    Number(u8),
    Nested(Box<Value>),
}
impl TryFrom<Value> for u8 {
    type Error = ();
    fn try_from(value: Value) -> Result<Self, ()> {
        if let Value::Number(x) = value {
            Ok(x + 1)
        } else {
            Err(())
        }
    }
}
impl TryFrom<&Value> for u8 {
    type Error = ();
    fn try_from(value: &Value) -> Result<Self, ()> {
        if let Value::Number(x) = value {
            Ok(*x)
        } else {
            Err(())
        }
    }
}
fn cast<'a, T, U>(value: &'a Value, other: Value) -> (T, U)
where
    T: TryFrom<&'a Value, Error = ()>,
    U: TryFrom<Value, Error = ()>,
{
    let borrowed = if let Value::Nested(inner) = value {
        <T>::try_from(inner)
    } else {
        T::try_from(value)
    };
    (borrowed.unwrap(), U::try_from(other).unwrap())
}
fn main() {
    let inner = Value::Nested(Box::new(Value::Number(8)));
    let (a, b) = cast::<u8, u8>(&inner, Value::Number(8));
    println!("{} {}", a, b);
}
