fn split_slice<'a, 'p>(text: &'a str, chars: &'p [char]) -> std::str::Split<'a, &'p [char]> {
    text.split(chars)
}

fn main() {
    let version = String::from("4.0.18-git");
    let mut pieces = version.trim().split(['.', '-']);
    println!("{} {} {} {}", pieces.next().unwrap(), pieces.next().unwrap(), pieces.next().unwrap(), pieces.next().unwrap());

    let separators = ['é', '🦀'];
    let mut pieces: std::str::Split<'_, &[char; 2]> = "éa🦀éb🦀".split(&separators);
    assert_eq!(pieces.next(), Some(""));
    assert_eq!(pieces.next_back(), Some(""));
    assert_eq!(pieces.next(), Some("a"));
    assert_eq!(pieces.next_back(), Some("b"));
    assert_eq!(pieces.next(), Some(""));
    assert_eq!(pieces.next_back(), None);

    let chars: &[char] = &separators;
    let mut reversed = split_slice("🦀éx", chars).rev();
    assert_eq!(reversed.next(), Some("x"));
    assert_eq!(reversed.next(), Some(""));
    assert_eq!(reversed.next(), Some(""));
    assert_eq!(reversed.next(), None);

    let mut empty = "".split([]);
    assert_eq!(empty.next_back(), Some(""));
    assert_eq!(empty.next(), None);
    assert_eq!("unbroken".split([]).next(), Some("unbroken"));
}
