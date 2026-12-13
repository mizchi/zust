struct Primary(u8);
struct Secondary(u8);
struct Source(bool);
struct ConversionError;
struct Failure;

trait Encode<T> {
    type Error;
    fn bytes(&self) -> Result<T, Self::Error>;
}

impl Encode<Primary> for Source {
    type Error = ConversionError;
    fn bytes(&self) -> Result<Primary, Self::Error> { Ok(Primary(3)) }
}

impl Encode<Secondary> for Source {
    type Error = ConversionError;
    fn bytes(&self) -> Result<Secondary, Self::Error> {
        if self.0 { Err(ConversionError) } else { Ok(Secondary(7)) }
    }
}

fn convert(_: ConversionError) -> Failure { Failure }

fn through_try(source: &Source) -> Result<u8, Failure> {
    let bytes: Secondary = source.bytes().map_err(convert)?;
    Ok(bytes.0)
}

fn primary(source: &Source) -> Result<u8, ConversionError> {
    let bytes: Primary = source.bytes()?;
    Ok(bytes.0)
}

fn main() {
    let source = Source(false);
    let mapped: Result<Secondary, Failure> = source.bytes().map_err(convert);
    assert_eq!(mapped.ok().unwrap().0, 7);
    assert_eq!(through_try(&source).ok(), Some(7));
    assert_eq!(primary(&source).ok(), Some(3));
    assert!(through_try(&Source(true)).is_err());
}
