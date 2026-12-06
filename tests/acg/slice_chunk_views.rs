fn main() {
    let data = [1u16, 2, 3, 4, 5];
    let (pairs, tail) = data.as_chunks::<2>();
    let (too_large, rest) = data[..].as_chunks::<6>();
    let empty: [u8; 0] = [];
    let (empty_chunks, empty_tail) = empty.as_chunks::<2>();
    let zst = [(); 5];
    let (zst_chunks, zst_tail) = zst.as_chunks::<2>();
    println!(
        "{} {} {} {} {} {} {}",
        pairs.len(),
        pairs[1][0],
        tail[0],
        too_large.len(),
        rest.len(),
        empty_chunks.len() + empty_tail.len(),
        zst_chunks.len() + zst_tail.len()
    );

    let mut data = [9u8, 8, 7, 6, 5];
    let (pairs, tail) = data[1..].as_chunks_mut::<3>();
    pairs[0][1] = 42;
    tail[0] = 17;
    if let Some((first, rest)) = data.split_first_mut() {
        *first = 10;
        rest[0] = 11;
    }
    let is_empty = data[..0].split_first_mut().is_none();
    println!("{:?} {}", &data[..], is_empty);
}
