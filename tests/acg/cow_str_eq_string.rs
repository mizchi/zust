// A `Cow<str>` compares with a String by its text, either side, Owned or Borrowed (#478 review)
use std::borrow::Cow;
fn main() {
    let expected = "hello".to_string();
    let b = String::from_utf8_lossy(b"hello");
    let o = String::from_utf8_lossy(b"hello\xff");
    let fffd = "hello\u{FFFD}".to_string();
    println!("{} {} {} {}", matches!(b, Cow::Borrowed(_)), b == expected, expected == b, b != expected);
    println!("{} {} {} {}", matches!(o, Cow::Owned(_)), o == fffd, fffd == o, o == expected);
    let c: Cow<str> = Cow::Owned("x".to_string());
    println!("{} {}", c == "x".to_string(), "y".to_string() != c);
}
