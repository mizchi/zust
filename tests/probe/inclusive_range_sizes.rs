fn span<T>(it: &impl Iterator<Item = T>) -> (usize, Option<usize>) {
    it.size_hint()
}
fn main() {
    assert_eq!(span(&(-128i8..=127)), (256, Some(256)));
    assert_eq!((-128i8..=127).len(), 256);
    assert_eq!(span(&(-32768i16..=32767)), (65536, Some(65536)));
    let mut last = 7u16..=7;
    assert_eq!(last.len(), 1);
    assert_eq!(last.next_back(), Some(7));
    assert_eq!(last.len(), 0);
    assert_eq!(last.size_hint(), (0, Some(0)));
    let reversed = 8u8..=7;
    assert_eq!(reversed.len(), 0);
    assert_eq!(reversed.size_hint(), (0, Some(0)));
    assert_eq!((0usize..=usize::MAX).size_hint(), (usize::MAX, None));
    assert_eq!((1usize..=usize::MAX).size_hint(), (usize::MAX, Some(usize::MAX)));
    assert_eq!((i128::MIN..=i128::MAX).size_hint(), (usize::MAX, None));
    assert_eq!(('\u{d7ff}'..='\u{e000}').size_hint(), (2, Some(2)));
}
