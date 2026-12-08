// `Cow::into_owned` as a fn value for a `Cow<str>` (hyper-util's matcher.rs)
use std::borrow::Cow;

fn owned(pass: Option<Cow<'_, str>>) -> String {
    pass.map_or_else(String::new, Cow::into_owned)
}

fn main() {
    println!("[{}]", owned(Some(Cow::Borrowed("pw"))));
    println!("[{}]", owned(Some(Cow::Owned(String::from("own")))));
    println!("[{}]", owned(None));
    let names: Vec<Cow<'_, str>> = vec![Cow::Borrowed("a"), Cow::Owned("b".to_string())];
    let all: Vec<String> = names.into_iter().map(Cow::into_owned).collect();
    println!("{:?}", all);
}
