use std::borrow::Cow;

fn text<'a>(name: &'a str) -> Cow<'a, str> {
    let mut result = Cow::from("");
    result.to_mut().push_str(name);
    result
}

fn bytes(value: &[u8]) -> Cow<'_, [u8]> {
    Cow::from(value)
}

fn main() {
    let owned: Cow<'_, str> = Cow::from(String::from("owned"));
    let backing = String::from("borrowed");
    let borrowed: Cow<'_, str> = Cow::from(&backing);
    println!("{} {} {} {}", text("ok"), bytes(b"x")[0], owned, borrowed);
}
