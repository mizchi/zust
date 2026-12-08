use std::borrow::Cow;

trait Buffer {
    type Text: From<String>;
}

impl Buffer for String {
    type Text = String;
}

impl<'a> Buffer for &'a str {
    type Text = Cow<'a, str>;
}

struct Wrapped(String);

impl Wrapped {
    fn from(text: String) -> Self {
        Self(format!("inherent {text}"))
    }
}

impl From<String> for Wrapped {
    fn from(text: String) -> Self {
        Self(format!("trait {text}"))
    }
}

impl Buffer for Wrapped {
    type Text = Wrapped;
}

fn convert<B: Buffer>(value: Option<String>) -> Option<B::Text> {
    value.map(B::Text::from)
}

fn callback<B: Buffer>() -> fn(String) -> B::Text {
    <B::Text as From<String>>::from
}

fn main() {
    println!("{}", convert::<String>(Some("owned".to_string())).unwrap());
    println!("{}", convert::<&str>(Some("cow".to_string())).unwrap());
    println!("{}", convert::<Wrapped>(Some("wrapped".to_string())).unwrap().0);
    println!("{}", callback::<String>()("callback".to_string()));
    println!("{}", Wrapped::from("wrapped".to_string()).0);
}
