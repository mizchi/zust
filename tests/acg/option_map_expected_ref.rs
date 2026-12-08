struct Source(u8);
struct Target(u8);
struct Other(u8);

impl From<Source> for Target {
    fn from(value: Source) -> Self {
        Target(value.0)
    }
}

impl From<Source> for Other {
    fn from(value: Source) -> Self {
        Other(value.0)
    }
}

struct Spanning<T>(T);

impl<T> Spanning<T> {
    fn into_inner(self) -> T {
        self.0
    }
}

trait Parse: Sized {
    fn read(value: u8) -> Self;
}

impl Parse for Source {
    fn read(value: u8) -> Self {
        Source(value)
    }
}

trait ParseMultiple: Parse {
    fn attrs<P>(source: impl AsRef<[u8]>, _parser: &P) -> Result<Option<Spanning<Self>>, u8> {
        Ok(Some(Spanning(Self::read(source.as_ref()[0]))))
    }
}

impl ParseMultiple for Source {}

struct Expansion<'a> {
    attrs: Option<&'a Target>,
}

impl Expansion<'_> {
    fn expand(&self) -> Result<u8, u8> {
        Ok(self.attrs.unwrap().0)
    }
}

fn read(source: &Vec<u8>) -> Result<u8, u8> {
    Expansion {
        attrs: Source::attrs(source, &())?
            .map(|attr| attr.into_inner().into())
            .as_ref(),
    }
    .expand()
}

fn main() {
    println!("{}", read(&vec![13u8]).unwrap());
}
