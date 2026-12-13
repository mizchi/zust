fn verify(tail: &mut [u8]) {
    let chunks = tail.chunks_exact_mut(4);
    debug_assert_eq!(chunks.into_remainder(), []);
}

fn main() {
    verify(&mut [0u8; 8]);
    let data = [5u16, 9];
    let slice: &[u16] = &data;
    let empty: &[u16] = &data[..0];
    assert!(slice != []);
    assert!(empty == []);
    assert_ne!(slice, []);
    assert_eq!(*empty, []);
}
