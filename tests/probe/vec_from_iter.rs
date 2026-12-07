fn main() {
    let strings = Vec::from_iter([String::from("one"), String::from("two")]);
    assert_eq!(strings, vec![String::from("one"), String::from("two")]);
    assert_eq!(Vec::from_iter((1..5).filter(|x| *x % 2 == 0)), vec![2, 4]);
    assert_eq!(Vec::from_iter([2, 3]), vec![2, 3]);
}
