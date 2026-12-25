fn parse(text: &str) -> Option<(Box<str>, Box<str>)> {
    let mut content = String::new();
    content.push_str(text);
    Some((content.into_boxed_str(), String::new().into_boxed_str()))
}
fn boxed_words() -> Option<Box<[u64]>> {
    Some(Vec::new().into_boxed_slice())
}
fn main() {
    for text in ["", "ok"] {
        match parse(text) {
            Some((s, suffix)) => println!("{} {}", s.len(), suffix.len()),
            None => println!("lost string"),
        }
    }
    if let Some(words) = boxed_words() {
        let mut v = words.into_vec();
        v.push(7);
        println!("{}", v[0]);
    }
    let mut s = String::new().into_boxed_str().into_string();
    s.push('x');
    println!("{}", s);
    let reserved = String::with_capacity(32).into_boxed_str();
    println!("{}", reserved.len());
}
