use std::ops::Deref;

struct Wrapper<T>(T);

impl<T> Deref for Wrapper<T> {
    type Target = T;

    fn deref(&self) -> &T {
        &self.0
    }
}

trait Bytes {
    fn as_bytes(&self) -> &[u8];
}

impl Bytes for &[u8] {
    fn as_bytes(&self) -> &[u8] {
        &[99]
    }
}

impl<T: Bytes> Bytes for Wrapper<T> {
    fn as_bytes(&self) -> &[u8] {
        self.0.as_bytes()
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
    assert_eq!(slice.as_bytes(), &[99]);
}
