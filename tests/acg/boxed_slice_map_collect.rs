struct Value(u8);

impl From<u8> for Value {
    fn from(value: u8) -> Self {
        Value(value)
    }
}

fn encode<T: Into<Value>>(values: Box<[T]>) -> Box<[Value]> {
    let converted: Box<[Value]> = values.into_vec().into_iter().map(|value| value.into()).collect();
    converted
}

fn main() {
    let values = encode(vec![4u8, 8].into_boxed_slice());
    assert_eq!(values[0].0, 4);
    assert_eq!(values[1].0, 8);
}
