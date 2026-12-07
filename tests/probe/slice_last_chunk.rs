fn ends_with_path_separator(bytes: &[u8]) -> bool {
    matches!(bytes.last_chunk(), Some([b':', b':']))
}

fn last_pair(bytes: &[u8]) -> Option<&[u8; 2]> {
    bytes.last_chunk()
}

fn main() {
    assert!(ends_with_path_separator(b"name::"));
    assert!(!ends_with_path_separator(b":"));
    assert_eq!(last_pair(b"abcd"), Some(b"cd"));
    assert_eq!(last_pair(b"a"), None);

    let bytes = vec![1u8, 2, 3];
    let Some([a, b]) = bytes.last_chunk() else { panic!("missing suffix") };
    assert_eq!((*a, *b), (2, 3));
    assert_eq!(bytes.last_chunk::<0>(), Some(&[]));
    let empty: &[u8] = &[];
    assert_eq!(empty.last_chunk::<0>(), Some(&[]));
    assert_eq!(empty.last_chunk::<1>(), None);
}
