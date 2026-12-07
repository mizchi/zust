fn main() {
    let text = String::from("猫abcé");
    let starts = ['猫', '/'];
    let ends = ['é', '*'];
    let empty: &[char] = &[];
    println!("{} {} {}", text.starts_with(starts), text.starts_with(&starts), text.starts_with(&starts[..]));
    println!("{} {} {}", text.ends_with(ends), text.ends_with(&ends), text.ends_with(&ends[..]));
    println!("{} {} {} {}", text.starts_with(ends), text.ends_with(starts), text.starts_with(empty), "".ends_with(ends));
    println!("{} {} {}", text.starts_with("猫a"), text.ends_with('é'), text.starts_with(|c: char| c == '猫'));
}
