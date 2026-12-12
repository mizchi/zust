use std::ffi::OsString;

struct Word(&'static str);

impl From<Word> for std::ffi::OsString {
    fn from(value: Word) -> Self {
        OsString::from(value.0)
    }
}

fn main() {
    let mut text = String::from("a");
    text.push('b');
    assert_eq!(text, "ab");

    let mut qualified = std::string::String::from("x");
    qualified.push('y');
    assert_eq!(qualified, "xy");

    let mut os = OsString::from(Word("a"));
    os.push("c");
    assert_eq!(os, "ac");
}
