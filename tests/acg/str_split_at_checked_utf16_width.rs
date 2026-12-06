fn main() {
    let text = "Aé𐀀";
    for mid in [0, 1, 2, 3, 4, 7, 8, usize::MAX] {
        match text.split_at_checked(mid) {
            Some((left, right)) => println!("{left}|{right}"),
            None => println!("invalid"),
        }
    }
    println!("{} {}", '\u{FFFF}'.len_utf16(), char::len_utf16('\u{10000}'));
    println!("{}", str::split_at_checked(text, 3).unwrap().1);
}
