use std::ffi::OsStr;
trait Prefix {
    fn starts_with(&self, bytes: &[u8]) -> bool;
}
impl Prefix for str {
    fn starts_with(&self, _: &[u8]) -> bool {
        false
    }
}
trait OsBytes {
    fn starts_with(&self, bytes: &[u8]) -> bool;
    fn trim_left_matches(&self, ch: u8) -> &OsStr;
}
impl OsBytes for OsStr {
    fn starts_with(&self, bytes: &[u8]) -> bool {
        self.as_encoded_bytes().starts_with(bytes)
    }
    fn trim_left_matches(&self, ch: u8) -> &OsStr {
        if self.as_encoded_bytes().first() == Some(&ch) {
            OsStr::new("after")
        } else {
            self
        }
    }
}
fn flag(s: &OsStr) -> (bool, bool) {
    let trimmed = s.trim_left_matches(b'-');
    (s.starts_with(b"--"), trimmed.starts_with(b"af"))
}
fn equals(value: Option<&OsStr>) -> bool {
    if let Some(s) = value {
        return s.starts_with(&[b'=']) && s.trim_left_matches(b'=').starts_with(b"af");
    }
    false
}
fn main() {
    assert!(equals(Some(OsStr::new("=test"))));
    assert!(!equals(None));
    println!(
        "{:?} {:?} {}",
        flag(OsStr::new("--test")),
        flag(OsStr::new("word")),
        "str".starts_with("s")
    );
}
