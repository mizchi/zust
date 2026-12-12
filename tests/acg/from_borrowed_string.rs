fn own<T: Into<String>>(text: T) -> String {
    text.into()
}

fn main() {
    let mut input = String::from("λ");
    let first = own(&input);
    let second = <String as From<&String>>::from(&input);
    input.push('!');
    assert_eq!(first.as_str(), "λ");
    assert_eq!(second.as_str(), "λ");
    assert_eq!(input.as_str(), "λ!");
}
