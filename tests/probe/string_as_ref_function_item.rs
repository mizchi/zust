fn text(value: &Option<String>) -> Option<&str> {
    value.as_ref().map(String::as_ref)
}

fn main() {
    let value = Some(String::from("expected"));
    assert_eq!(text(&value), Some("expected"));
    assert_eq!(text(&None), None);
    let bytes: &[u8] = value.as_ref().unwrap().as_ref();
    assert_eq!(bytes, b"expected");
}
