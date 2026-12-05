fn main() {
    let entries: &[[u8; 2]] = &[[3, 2], [6, 4]];
    let same_entries = [[3, 2], [6, 4]];
    assert_eq!(entries, same_entries);
    assert!(entries == [[3, 2], [6, 4]]);
    assert!(entries != [[3, 2], [6, 5]]);
}
