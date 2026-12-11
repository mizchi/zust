#[repr(transparent)]
struct Text(str);

impl Text {
    fn new(text: &mut str) -> &mut Self {
        unsafe { &mut *(text as *mut str as *mut Self) }
    }

    fn bytes(&self) -> &[u8] {
        self.0.as_bytes()
    }

    fn len(&self) -> usize {
        self.0.len()
    }

    fn uppercase(&mut self) {
        self.0.make_ascii_uppercase();
    }
}

fn main() {
    let mut input = String::from("abcé");
    let text = Text::new(input.as_mut_str());
    assert_eq!(text.len(), 5);
    text.uppercase();
    assert_eq!(text.bytes(), "ABCé".as_bytes());
    assert_eq!(input, "ABCé");
}
