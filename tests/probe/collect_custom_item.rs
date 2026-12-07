enum Pair<T, P> {
    Punctuated(T, P),
    End(T),
}

struct Punctuated<T, P> {
    first: Option<T>,
    separator: Option<P>,
}

impl<T, P> FromIterator<Pair<T, P>> for Punctuated<T, P> {
    fn from_iter<I: IntoIterator<Item = Pair<T, P>>>(source: I) -> Self {
        match source.into_iter().next() {
            Some(Pair::End(value)) => Self { first: Some(value), separator: None },
            Some(Pair::Punctuated(value, sep)) => Self { first: Some(value), separator: Some(sep) },
            None => Self { first: None, separator: None },
        }
    }
}

impl<T, P> FromIterator<T> for Punctuated<T, P> {
    fn from_iter<I: IntoIterator<Item = T>>(source: I) -> Self {
        Self { first: source.into_iter().next(), separator: None }
    }
}

struct Predicate {
    bounds: Punctuated<u32, char>,
}

fn collect(bound: u32) -> Predicate {
    Predicate { bounds: Some(Pair::End(bound)).into_iter().collect() }
}

fn main() {
    let predicate = collect(42);
    assert_eq!(predicate.bounds.first, Some(42));
    assert_eq!(predicate.bounds.separator, None);
    let punctuated: Punctuated<u32, char> = Some(Pair::Punctuated(8, ',')).into_iter().collect();
    assert_eq!(punctuated.first, Some(8));
    assert_eq!(punctuated.separator, Some(','));
    let unpunctuated: Punctuated<u32, char> = [7].into_iter().collect();
    assert_eq!(unpunctuated.first, Some(7));
    assert_eq!(unpunctuated.separator, None);
}
