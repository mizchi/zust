fn main() {
    for c in ['A', '1', 'ﬄ', 'ل', 'ِ', '١', 'Ⅳ', 'ǅ', '—'] {
        println!(
            "{} {} {} {} {}",
            c.is_alphabetic(),
            c.is_numeric(),
            c.is_alphanumeric(),
            c.is_uppercase(),
            c.is_lowercase()
        );
    }

    println!("{} {} {}", 'ﬄ'.to_uppercase(), 'İ'.to_lowercase(), 'ΐ'.to_uppercase());
    let mut upper = 'ﬄ'.to_uppercase();
    assert_eq!(upper.next(), Some('F'));
    println!("{}", upper);
    let lowered: String = 'İ'.to_lowercase().collect();
    println!("{}", lowered);
}
