use std::fmt::{self, Display, Formatter};
use std::str::EscapeDebug;

struct Escaped<'a>(&'a str);

impl Display for Escaped<'_> {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        // This is how anyhow escapes context text in its Debug implementation.
        Display::fmt(&self.0.escape_debug(), f)
    }
}

fn escaped(s: &str) -> EscapeDebug<'_> {
    s.escape_debug()
}

fn main() {
    let s = "hi '\\\"\u{0}\u{1}\t\r\n\u{7f}\u{ad}\u{378}e\u{301}\u{20dd}\u{200b}\u{fe0f}漢😀";
    println!("[{}]", Escaped(s));
    let v = String::from(s);
    println!("[{}]", v.escape_debug().collect::<String>());
    let mut it = escaped("\n漢😀");
    assert_eq!(it.size_hint(), (0, None));
    assert_eq!(it.next(), Some('\\'));
    assert_eq!(it.size_hint(), (1, None));
    println!("[{}] [{}]", it, it.clone().collect::<String>());
    assert_eq!(it.next(), Some('n'));
    assert_eq!(it.next(), Some('漢'));
    assert_eq!(it.next(), Some('😀'));
    assert_eq!(it.size_hint(), (0, Some(0)));
    assert_eq!(it.next(), None);
    assert_eq!(it.next(), None);
    assert_eq!("".escape_debug().next(), None);
}
