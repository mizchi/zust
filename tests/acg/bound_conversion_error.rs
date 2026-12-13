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

fn convert_loop<K, V>(pairs: [(K, V); 1]) -> Result<(Key, Value), ConversionError<K::Error, V::Error>>
where
    K: TryInto<Key>,
    V: TryInto<Value>,
{
    for (key, value) in pairs {
        let key = key.try_into().map_err(ConversionError::key)?;
        let value = value.try_into().map_err(ConversionError::value)?;
        return Ok((key, value));
    }
    unreachable!()
}

fn convert_destructured<K, V>(pairs: [(K, V); 1]) -> Result<(Key, Value), ConversionError<K::Error, V::Error>>
where
    K: TryInto<Key>,
    V: TryInto<Value>,
{
    let [(key, value)] = pairs;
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
    let (k, v) = convert_loop([(7u8, 23u8)]).unwrap();
    assert_eq!((k.0, v.0), (7, 23));
    assert!(matches!(convert_loop([(7u8, 143u8)]), Err(ConversionError::Value(143))));
    let (k, v) = convert_destructured([(11u8, 31u8)]).unwrap();
    assert_eq!((k.0, v.0), (11, 31));
    assert!(matches!(convert_destructured([(11u8, 143u8)]), Err(ConversionError::Value(143))));
}
