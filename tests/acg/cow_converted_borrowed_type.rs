use std::borrow::Cow;

fn convert<'a, Input, Borrowed>(input: Input) -> Cow<'a, Borrowed>
where
    Input: Into<Cow<'a, Borrowed>>,
    Borrowed: ToOwned + ?Sized + 'a,
{
    input.into()
}

fn main() {
    let text = convert("alpha");
    let raw: &[u8] = &[21, 34];
    let numbers = convert(raw);
    println!("{} {}", text.len(), numbers[1]);
}
