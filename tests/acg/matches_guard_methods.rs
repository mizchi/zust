fn accepts(object: Option<&str>) -> bool {
    matches!(object, Some(text) if !text.replace("'static", "").contains('\''))
}

fn main() {
    for input in [Some("'static"), Some("'a"), None] {
        println!("{}", accepts(input));
    }
    let text = "outer";
    let matched = matches!(Some("one"), Some(text) if text.replace("one", "two").starts_with('t'));
    println!("{matched} {text}");
}
