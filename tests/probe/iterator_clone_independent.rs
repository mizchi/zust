fn main() {
    let values = [11u32, 22];
    let mut iter = values.iter().filter(|value| **value > 0).map(|value| *value);

    assert_eq!(iter.clone().next(), Some(11));
    assert_eq!(iter.next(), Some(11));
    assert_eq!(iter.next(), Some(22));
    println!("clone has its own cursor");
}
