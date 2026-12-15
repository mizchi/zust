struct Value(u8);

trait Decode: Sized {
    fn decode(value: Value) -> Result<Self, Value> {
        Self::decode_ref(&value).ok_or(value)
    }

    fn decode_ref(value: &Value) -> Option<Self>;
}

impl Decode for u8 {
    fn decode_ref(value: &Value) -> Option<Self> {
        Some(value.0)
    }
}

trait Cast: Sized {
    fn cast(value: &Value) -> Option<Self>;
}

impl<T: Cast> Decode for T {
    fn decode(value: Value) -> Result<Self, Value> {
        Self::cast(&value).ok_or(value)
    }

    fn decode_ref(value: &Value) -> Option<Self> {
        Self::cast(value)
    }
}

fn decode_all<T: Decode>(values: Vec<Value>) -> Result<Box<[T]>, &'static str> {
    values.into_iter().map(|value| T::decode(value).map_err(|_| "wrong type")).collect()
}

fn main() {
    let values = decode_all::<u8>(vec![Value(4), Value(8)]).unwrap();
    assert_eq!(&*values, &[4, 8]);
}
