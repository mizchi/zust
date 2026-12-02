fn dangling() -> &'static str {
    let text = String::from("ABCDE");
    text.char_indices().as_str()
}
fn main() {
    println!("{}", dangling());
}
