use std::borrow::Cow;

#[derive(Clone)]
struct Record {
    id: u32,
}

fn text<'a>(value: &'a Cow<'_, String>) -> Option<&'a str> {
    Some(value)
}

fn record<'a>(value: &'a Cow<'_, Record>) -> &'a Record {
    value
}

fn main() {
    let backing = String::from("borrowed");
    let mut borrowed: Cow<'_, String> = Cow::Borrowed(&backing);
    let owned: Cow<'_, String> = Cow::Owned(String::from("owned"));
    println!("{} {}", text(&borrowed).unwrap(), text(&owned).unwrap());
    borrowed.to_mut().push('!');
    println!("{} {}", backing, borrowed.into_owned());

    let value = Record { id: 42 };
    let borrowed: Cow<'_, Record> = Cow::Borrowed(&value);
    println!("{} {}", record(&borrowed).id, borrowed.clone().into_owned().id);
}
