fn numbers() -> Box<dyn Iterator<Item = u32>> {
    Box::new(vec![11u32, 22, 33, 44].into_iter())
}

fn main() {
    let mut iter = numbers();
    let mut visited = 0;
    assert!(iter.any(|value| {
        visited += 1;
        value == 22
    }));
    assert_eq!(visited, 2);

    let borrowed = &mut iter;
    assert!(Iterator::any(borrowed, |value| value == 33));
    assert_eq!(iter.next(), Some(44));
    assert!(numbers().any(|value| value == 44));
}
