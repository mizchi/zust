trait Size {
    fn size(&self) -> usize;
}

impl Size for str {
    fn size(&self) -> usize {
        self.len()
    }
}

fn size(s: &String) -> usize {
    (**s).size()
}

struct Text(String);

impl std::ops::Deref for Text {
    type Target = str;

    fn deref(&self) -> &str {
        self.0.as_str()
    }
}

fn parse_value(text: &Text) -> Result<Option<u16>, u8> {
    let parsed = text.parse();
    let value = parsed.or_else(|_| Err(1u8))?;
    Ok(Some(value))
}

fn main() {
    let mut s = String::from("abcé");
    println!("{} {}", size(&s), (*s).len());
    (*s).make_ascii_uppercase();
    println!("{}", s);
    println!("{:?}", parse_value(&Text(String::from("713"))));

    let shared = &s;
    let other = String::from("ABCé");
    println!("{} {} {}", **shared == other, other != **shared, **shared == *other);
}
