fn dangling() -> &'static str {
    let text = String::from("ABCDE");
    text[1..].char_indices().as_str()
}
fn main() {
    println!("{}", dangling());
}
