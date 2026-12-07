fn main() {
    let name = "label".to_string();
    let borrowed: Vec<&str> = [7u8].into_iter().map(|_| name.as_str()).collect();
    let moved = name;
    println!("{moved} {}", borrowed[0]);
}
