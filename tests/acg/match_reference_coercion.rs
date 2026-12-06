enum Name<'a> {
    Borrowed(&'a str),
    Owned(String),
}

impl Name<'_> {
    fn length(&self) -> usize {
        let text = match self {
            Self::Borrowed(s) => s,
            Self::Owned(s) => s.as_str(),
        };
        text.len()
    }

    fn text(&self) -> &str {
        match self {
            Self::Borrowed(s) => s,
            Self::Owned(s) => s.as_str(),
        }
    }
}

fn main() {
    let borrowed = Name::Borrowed("borrowed");
    let owned = Name::Owned(String::from("owned"));
    println!("{} {} {} {}", borrowed.text(), owned.text(), borrowed.length(), owned.length());
}
