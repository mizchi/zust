enum Payload<'a> { Owned(String), Borrowed(&'a str) }
fn invalid<'a>(input: &'a str) -> Option<&'a str> {
    let owned = input.to_owned();
    let payload = Payload::Borrowed(owned.as_str());
    let result = match payload {
        Payload::Borrowed(text) => Some(text),
        Payload::Owned(text) => { drop(text); None }
    };
    result
}
fn main() {
    println!("{:?}", invalid("input"));
}
