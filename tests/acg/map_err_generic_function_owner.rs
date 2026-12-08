struct Spanned<T>(T);

impl<T> Spanned<T> {
    fn from<U>(input: Spanned<U>) -> Spanned<T>
    where
        T: From<U>,
    {
        Spanned(input.0.into())
    }
}

fn normalize(input: Result<u32, Spanned<u8>>) -> Result<u32, Spanned<u32>> {
    let output = input.map_err(Spanned::from)?;
    Ok(output)
}

struct Report(u32);

impl From<Spanned<u32>> for Report {
    fn from(value: Spanned<u32>) -> Self {
        Self(value.0)
    }
}

fn report(input: Result<u32, Spanned<u8>>) -> Result<u32, Report> {
    let output = input.map_err(Spanned::from)?;
    Ok(output)
}

fn main() {
    assert!(matches!(normalize(Err(Spanned(42))), Err(Spanned(42))));
    assert!(matches!(normalize(Ok(7)), Ok(7)));
    assert!(matches!(report(Err(Spanned(42))), Err(Report(42))));
}
