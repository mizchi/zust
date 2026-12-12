struct Text(&'static str);

impl AsRef<str> for Text {
    fn as_ref(&self) -> &str {
        self.0
    }
}

impl AsRef<[u8]> for Text {
    fn as_ref(&self) -> &[u8] {
        self.0.as_bytes()
    }
}

fn text(value: &dyn AsRef<str>) -> &str {
    value.as_ref()
}

fn bytes(value: &dyn AsRef<[u8]>) -> &[u8] {
    value.as_ref()
}

fn main() {
    let value = Text("hello");
    assert_eq!(text(&value), "hello");
    assert_eq!(bytes(&value), b"hello");
}
