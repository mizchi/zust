#[derive(Debug)]
struct Wrapped<E, Marker> {
    error: E,
    marker: Marker,
}

impl<E, Marker: Default> From<E> for Wrapped<E, Marker> {
    fn from(error: E) -> Self {
        Self {
            error,
            marker: Marker::default(),
        }
    }
}

fn convert(input: Result<u32, u16>) -> Result<u32, Wrapped<u16, bool>> {
    Ok(input?)
}

fn convert_unit(input: Result<u32, ()>) -> Result<u32, Wrapped<(), u8>> {
    Ok(input?)
}

fn main() {
    let err = convert(Err(17)).unwrap_err();
    let unit = convert_unit(Err(())).unwrap_err();
    println!("{} {}", err.error, err.marker);
    println!("{}", unit.marker);
    println!("{}", convert(Ok(5)).unwrap());
}
