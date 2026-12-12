fn check<I: ExactSizeIterator<Item = u64> + Clone>(mut values: I) {
    let mut independent = values.clone();
    assert_eq!(values.len(), 1);
    assert_eq!(values.size_hint(), (1, Some(1)));
    assert_eq!(values.next(), Some(9));
    assert_eq!(values.len(), 0);
    assert_eq!(values.size_hint(), (0, Some(0)));
    assert_eq!(values.clone().len(), 0);
    assert_eq!(independent.next(), Some(9));
}

fn main() {
    check(core::iter::once(9u64));

    struct Value;
    assert_eq!(core::iter::once(Value).len(), 1);
}
