use std::borrow::Cow;

#[derive(Clone)]
struct Callable(u32);

fn from_word<'a>(preferred: &'a Option<Callable>, value: Option<u32>) -> Option<Cow<'a, Callable>> {
    preferred.as_ref().map(Cow::Borrowed).or_else(|| {
        let value = value?;
        Some(Cow::Owned(Callable(value)))
    })
}

fn main() {
    let initial = Some(Callable(7));
    let borrowed = from_word(&initial, None).unwrap();
    let owned = from_word(&None, Some(42)).unwrap();
    let missing = from_word(&None, None).map(|item| item.0);
    println!("{} {} {:?}", borrowed.0, owned.0, missing);

    let array = [1u32, 2, 3];
    let explicit = Cow::<[u32]>::Borrowed(&array);
    let expected: Cow<'_, [u32]> = Cow::Borrowed(&array);
    println!("{} {}", explicit.len(), expected.len());
}
