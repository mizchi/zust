fn same(s: &&&str, t: &&&str) -> bool {
    s == t
}
fn bytes(s: &&&&[u8], t: &&&&[u8]) -> bool {
    s != t
}
fn main() {
    let text = String::from("abc");
    let name = text.as_str();
    let args = vec!["bad", "abc"];
    println!("{}", args.iter().find(|a| &&name == a).unwrap());
    println!("{} {}", same(&&name, &&"abc"), same(&&name, &&"abd"));
    let data: &[u8] = b"abc";
    println!(
        "{} {}",
        bytes(&&&name.as_bytes(), &&&data),
        bytes(&&&"abd".as_bytes(), &&&data)
    );
}
