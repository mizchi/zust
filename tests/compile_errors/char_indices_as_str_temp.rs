fn dangling() -> &'static str {
    String::from("ABCDE").as_str().char_indices().as_str()
}
fn main() {
    println!("{}", dangling());
}
