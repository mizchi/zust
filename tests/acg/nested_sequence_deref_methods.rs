use std::ops::Deref;

struct Wrapper<T>(T);

impl<T> Deref for Wrapper<T> {
    type Target = T;

    fn deref(&self) -> &T {
        &self.0
    }
}

fn main() {
    let text = Wrapper("λ!");
    assert_eq!(text.len(), 3);
    assert!(text.starts_with('λ'));
    assert_eq!(text.as_bytes(), "λ!".as_bytes());

    let bytes: &[u8] = &[2, 4];
    let slice = Wrapper(bytes);
    assert_eq!(slice.len(), 2);
    assert!(!slice.is_empty());
}
