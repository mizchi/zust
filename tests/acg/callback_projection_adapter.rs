trait Source {
    type Data;
    type Error;

    fn finish(self) -> (Self::Data, Self::Error);
}

struct Mapped<S, F>(S, F);

impl<S, F, E> Source for Mapped<S, F>
where
    S: Source,
    F: FnOnce(S::Error) -> E,
{
    type Data = S::Data;
    type Error = E;

    fn finish(self) -> (Self::Data, E) {
        let (data, error) = self.0.finish();
        (data, (self.1)(error))
    }
}

trait SourceExt: Source + Sized {
    fn map_error<F, E>(self, f: F) -> Mapped<Self, F>
    where
        F: FnOnce(Self::Error) -> E,
    {
        Mapped(self, f)
    }

    fn boxed(self) -> Box<(Self::Data, Self::Error)> {
        Box::new(self.finish())
    }
}

impl<S: Source> SourceExt for S {}

struct TextSource;

impl Source for TextSource {
    type Data = u32;
    type Error = &'static str;

    fn finish(self) -> (u32, &'static str) {
        (7, "example")
    }
}

struct Wrapped(Box<(u32, String)>);

fn wrap<S>(source: S) -> Wrapped
where
    S: Source<Data = u32>,
    S::Error: Into<String>,
{
    let boxed = source.map_error(Into::into).boxed();
    Wrapped(boxed)
}

fn main() {
    let result = wrap(TextSource);
    assert_eq!(result.0.0, 7);
    assert_eq!(result.0.1, "example");
}
