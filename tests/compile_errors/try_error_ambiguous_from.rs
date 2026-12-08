struct Spanned<T>(T);

impl<T> Spanned<T> {
    fn convert(input: Spanned<u8>) -> Spanned<T>
    where
        T: From<u8>,
    {
        Spanned(T::from(input.0))
    }
}

struct Report;

impl From<Spanned<u16>> for Report {
    fn from(_: Spanned<u16>) -> Self { Self }
}

impl From<Spanned<u32>> for Report {
    fn from(_: Spanned<u32>) -> Self { Self }
}

fn report(input: Result<u32, Spanned<u8>>) -> Result<u32, Report> {
    let value = input.map_err(Spanned::convert)?;
    Ok(value)
}

fn main() {
    let _ = report(Err(Spanned(1)));
}
