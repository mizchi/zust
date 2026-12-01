fn suffix(s: &str) -> &str {
    let mut indices = s.char_indices();
    indices.next();
    indices.as_str()
}

fn main() {
    let text = String::from("Aé漢😀Z");
    let mut indices = text.char_indices();
    println!("{}", indices.as_str());
    assert_eq!(indices.next(), Some((0, 'A')));
    assert_eq!(indices.next_back(), Some((10, 'Z')));
    let middle = indices.as_str();
    assert_eq!(indices.next(), Some((1, 'é')));
    println!("{} {}", middle, indices.as_str());
    assert_eq!(indices.next_back(), Some((6, '😀')));
    assert_eq!(indices.next_back(), Some((3, '漢')));
    assert_eq!(indices.next(), None);
    assert_eq!(indices.as_str(), "");
    println!("{}", suffix("é漢"));
    assert_eq!(text[1..].char_indices().as_str(), "é漢😀Z");
}
