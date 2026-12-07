fn invalid<'a>(input: &'a str) -> Option<&'a str> {
    let out = if !input.is_empty() {
        let owned = input.to_owned();
        let reference = owned.as_str();
        Some(reference)
    } else {
        None
    };
    out
}
fn main() {
    println!("{:?}", invalid("input"));
}
