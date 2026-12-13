#[derive(Debug)]
enum ConversionError<K, V> {
    Key(K),
    Value(V),
}

impl<K, V> ConversionError<K, V> {
    fn key(error: K) -> Self { ConversionError::Key(error) }
    fn value(error: V) -> Self { ConversionError::Value(error) }
}

struct Key(u8);
struct Value(u8);

fn convert<K, V>(key: K, value: V) -> Result<(Key, Value), ConversionError<K::Error, V::Error>>
where
    K: TryInto<Key>,
    V: TryInto<Value>,
{
    let key = key.try_into().map_err(ConversionError::key)?;
    let value = value.try_into().map_err(ConversionError::value)?;
    Ok((key, value))
}

impl TryFrom<u8> for Key {
    type Error = ();
    fn try_from(n: u8) -> Result<Self, ()> { Ok(Key(n)) }
}
impl TryFrom<u8> for Value {
    type Error = u8;
    fn try_from(n: u8) -> Result<Self, u8> {
        if n < 100 { Ok(Value(n)) } else { Err(n) }
    }
}

fn main() {
    let (k, v) = convert(5u8, 42u8).unwrap();
    assert_eq!((k.0, v.0), (5, 42));
    assert!(matches!(convert(5u8, 143u8), Err(ConversionError::Value(143))));
}
