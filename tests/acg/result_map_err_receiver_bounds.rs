struct Raw(u32);
struct Parsed(u32);
struct Spanned<T>(T);
struct RawError<E>(E);
struct Outer(u32);

impl TryFrom<Raw> for Parsed {
    type Error = RawError<u32>;

    fn try_from(raw: Raw) -> Result<Self, Self::Error> {
        if raw.0 == 0 { Err(RawError(42)) } else { Ok(Parsed(raw.0)) }
    }
}

impl<T> Spanned<T> {
    fn from<U>(value: Spanned<U>) -> Self
    where T: From<U>,
    {
        Spanned(T::from(value.0))
    }
}

impl From<RawError<u32>> for Outer {
    fn from(value: RawError<u32>) -> Self {
        Outer(value.0)
    }
}

fn read<E, R: TryFrom<Raw, Error = RawError<E>>>(raw: Raw) -> Result<Option<Spanned<R>>, Spanned<RawError<E>>> {
    match R::try_from(raw) {
        Ok(value) => Ok(Some(Spanned(value))),
        Err(e) => Err(Spanned(e)),
    }
}

fn parse(raw: Raw) -> Result<Option<Spanned<Parsed>>, Spanned<Outer>> {
    let value: Option<Spanned<Parsed>> = read(raw).map_err(Spanned::from)?;
    Ok(value)
}

fn main() {
    assert!(matches!(parse(Raw(7)), Ok(Some(Spanned(Parsed(7))))));
    assert!(matches!(parse(Raw(0)), Err(Spanned(Outer(42)))));
}
