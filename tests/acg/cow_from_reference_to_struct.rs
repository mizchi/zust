// From can choose Cow<str> by a borrowed argument even without an explicit target.
use std::borrow::Cow;
use std::fmt;

struct Label(String);

impl<'a> From<&'a Label> for Cow<'a, str> {
    fn from(label: &'a Label) -> Self {
        Cow::Borrowed(&label.0)
    }
}

impl fmt::Display for Label {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&Cow::from(self))
    }
}

fn main() {
    let label = Label(String::from("borrowed"));
    let text = Cow::from(&label);
    println!("{} {}", label, text);
}
