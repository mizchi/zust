fn uppercase(value: &mut str) {
    value.make_ascii_uppercase();
}

fn main() {
    let mut value = String::from("aZéλ ß!");
    value.make_ascii_uppercase();
    println!("{}", value);

    let borrowed = &mut value;
    borrowed.make_ascii_lowercase();
    println!("{}", value);

    let mut substring = String::from("xAbéZy");
    uppercase(substring.as_mut_str());
    println!("{}", substring);

    let mut empty = String::new();
    empty.as_mut_str().make_ascii_lowercase();
    println!("{}", empty.is_empty());
}
