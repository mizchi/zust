fn main() {
    println!("{:?}", "a\u{1}b\u{7f}\t");
    println!("{:?}", '\u{1}');
    println!("{:?}", "z\u{200b}z");

    println!(
        "{:?} {:?} {:?} {:?}",
        String::from("é\u{7f}"),
        '\u{200b}',
        "\u{301}a\u{301}",
        "'\"\\"
    );
}
